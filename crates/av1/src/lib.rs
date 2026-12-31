//! Single-threaded 8-bit AV1 decoder with shared per-frame scratch and compact
//! reference frames, adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
//!
//! All decoder logic is safe Rust (`#![deny(unsafe_code)]` inherited from the
//! crate root); only [`simd`] uses `unsafe` inside checked entry points.
#![deny(unsafe_code)]
#![allow(
    dead_code,
    unused_imports,
    unused_variables,
    unused_mut,
    non_upper_case_globals,
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::needless_range_loop,
    clippy::manual_range_contains,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::precedence,
    clippy::identity_op,
    clippy::erasing_op,
    clippy::unnecessary_cast,
    clippy::needless_return,
    clippy::assign_op_pattern,
    clippy::neg_cmp_op_on_partial_ord,
    clippy::type_complexity,
    clippy::excessive_precision,
    clippy::large_enum_variant,
    clippy::derivable_impls,
    clippy::manual_clamp,
    clippy::manual_swap,
    clippy::manual_memcpy,
    clippy::ptr_arg,
    clippy::explicit_counter_loop,
    clippy::nonminimal_bool,
    clippy::comparison_chain,
    clippy::single_match,
    clippy::let_and_return,
    clippy::needless_lifetimes,
    clippy::double_parens,
    clippy::unnecessary_unwrap,
    clippy::should_implement_trait,
    clippy::arc_with_non_send_sync,
    clippy::borrow_deref_ref,
    clippy::cast_abs_to_unsigned,
    clippy::chunks_exact_to_as_chunks,
    clippy::clone_on_copy,
    clippy::doc_lazy_continuation,
    clippy::eq_op,
    clippy::explicit_auto_deref,
    clippy::int_plus_one,
    clippy::into_iter_on_ref,
    clippy::large_const_arrays,
    clippy::len_zero,
    clippy::manual_div_ceil,
    clippy::manual_saturating_arithmetic,
    clippy::misrefactored_assign_op,
    clippy::needless_borrow,
    clippy::needless_ifs,
    clippy::needless_late_init,
    clippy::needless_option_as_deref,
    clippy::neg_multiply,
    clippy::partialeq_to_none,
    clippy::redundant_pattern_matching,
    clippy::redundant_static_lifetimes,
    clippy::unnecessary_fallible_conversions,
    clippy::unnecessary_mut_passed,
    clippy::unneeded_wildcard_pattern,
    clippy::upper_case_acronyms,
    clippy::useless_conversion,
    clippy::wrong_self_convention,
    clippy::zero_prefixed_literal
)]

pub(crate) mod align;
pub(crate) mod bitdepth;
pub(crate) mod cdef;
pub(crate) mod cdef_apply;
pub(crate) mod cdf;
pub(crate) mod compat;
pub(crate) mod ctx;
pub(crate) mod decode;
pub(crate) mod dequant_tables;
pub(crate) mod disjoint_mut;
pub(crate) mod env;
pub(crate) mod error;
pub(crate) mod filmgrain;
pub(crate) mod getbits;
pub(crate) mod headers;
pub(crate) mod internal;
pub(crate) mod intra_edge;
pub(crate) mod ipred;
pub(crate) mod ipred_prepare;
pub(crate) mod itx;
pub(crate) mod itx_1d;
pub(crate) mod levels;
pub(crate) mod lf_apply;
pub(crate) mod lf_mask;
pub(crate) mod loopfilter;
pub(crate) mod looprestoration;
pub(crate) mod lr_apply;
pub(crate) mod mc;
pub(crate) mod msac;
pub(crate) mod obu;
pub(crate) mod pal;
pub(crate) mod picture;
pub(crate) mod qm;
pub(crate) mod recon;
pub(crate) mod refmvs;
pub(crate) mod scan;
#[allow(unsafe_code)]
pub(crate) mod simd;
#[allow(unsafe_code)]
pub(crate) mod simd_itx;
pub(crate) mod tables;
#[cfg(test)]
mod tests;
pub(crate) mod warpmv;
pub(crate) mod wedge;

use std::cell::RefCell;
use std::mem;
use std::ops::Range;
use std::sync::Arc;

pub use error::{Rav1dError as Error, Rav1dError, Rav1dResult, Rav1dResult as Result};
pub use headers::{Rav1dColorRange as ColorRange, Rav1dPixelLayout as PixelLayout};
pub use picture::Rav1dPicture as Picture;

use headers::{Rav1dDecodeFrameType, Rav1dInloopFilterType};
use internal::{CArc, Rav1dContext, Rav1dDSPContext, Rav1dData, Rav1dState, Scratch};

/// The most frames in one packet: the one that's shown, and one that isn't for
/// each of the eight references. More would only cost time.
const MAX_CODED: u32 = 9;

/// Shared per-frame scratch reused across all emotes and stills.
pub struct DecoderScratch {
    fc: internal::Rav1dFrameContext,
    tc: RefCell<Box<internal::Rav1dTaskContext>>,
}

impl Default for DecoderScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl DecoderScratch {
    pub fn new() -> Self {
        let mut fc = internal::Rav1dFrameContext::default();
        fc.data.get_mut().lf.last_sharpness = u8::MAX;
        Self {
            fc,
            tc: RefCell::new(Box::new(internal::Rav1dTaskContext::new())),
        }
    }
}

/// Persistent per-stream AV1 decoder state (holds only `seq_hdr`, active
/// compact reference pictures, and reference CDFs — no per-frame scratch).
pub struct Stream {
    state: Rav1dState,
    /// The most pixels a frame is wide and high.
    limit: [u32; 2],
    /// What another reference like the picture of [`Stream::fit`] takes.
    reference: usize,
    apply_grain: bool,
}

impl Stream {
    /// Frames wider or higher than `max_side` are refused, also those that
    /// aren't shown.
    pub fn new(max_side: u32) -> Self {
        Self {
            state: Rav1dState::default(),
            limit: [max_side; 2],
            reference: 0,
            apply_grain: true,
        }
    }

    pub fn with_apply_grain(mut self, apply_grain: bool) -> Self {
        self.apply_grain = apply_grain;
        self
    }

    pub fn set_apply_grain(&mut self, apply_grain: bool) {
        self.apply_grain = apply_grain;
    }

    /// From now on no frame may be wider or higher than this one.
    pub fn fit(&mut self, picture: &Picture) {
        self.limit = [picture.width(), picture.height()];
        self.reference = picture.p.reference_bytes();
    }

    /// The most that the references take, now and with any frame that fits.
    pub fn most_bytes(&self) -> usize {
        let refs = self.state.refs.iter();
        refs.map(|kept| kept.bytes().max(self.reference)).sum()
    }

    pub fn flush(&mut self) {
        self.state = Rav1dState::default();
    }

    /// Decode one AV1 temporal unit directly from `file[range]` using the
    /// shared `scratch` workspace (zero packet copies).
    pub fn decode(
        &mut self,
        scratch: &mut DecoderScratch,
        file: Arc<[u8]>,
        range: Range<usize>,
    ) -> Rav1dResult<Picture> {
        self.decode_with_filters(scratch, file, range, Rav1dInloopFilterType::ALL)
    }

    pub(crate) fn decode_with_filters(
        &mut self,
        scratch: &mut DecoderScratch,
        file: Arc<[u8]>,
        range: Range<usize>,
        inloop_filters: Rav1dInloopFilterType,
    ) -> Rav1dResult<Picture> {
        let data = CArc::from_arc(file, range);
        if data.is_empty() {
            return Err(Rav1dError::InvalidArgument);
        }
        let ctx = Rav1dContext {
            fc: &scratch.fc,
            tc: &scratch.tc,
            dsp: &Rav1dDSPContext::INSTANCE,
            limit: self.limit,
            operating_point: 0,
            all_layers: false,
            strict_std_compliance: false,
            output_invisible_frames: false,
            inloop_filters,
            decode_frame_type: Rav1dDecodeFrameType::All,
        };
        self.state.n_coded = 0;
        let mut r#in = data;
        while !r#in.is_empty() {
            let len = obu::rav1d_parse_obus(&ctx, &mut self.state, &r#in)?;
            if len == 0 {
                return Err(Rav1dError::InvalidArgument);
            }
            r#in.slice_in_place_from(len..);
            if self.state.out.p.data.is_some() {
                let pic = mem::take(&mut self.state.out.p);
                self.state.out = Default::default();
                return self.finish_picture(pic);
            }
        }
        if self.state.out.p.data.is_some() {
            let pic = mem::take(&mut self.state.out.p);
            self.state.out = Default::default();
            return self.finish_picture(pic);
        }
        Err(Rav1dError::TryAgain)
    }

    fn finish_picture(&self, pic: Picture) -> Rav1dResult<Picture> {
        if self.apply_grain && pic.has_grain() {
            filmgrain::apply_grain(&pic)
        } else {
            Ok(pic)
        }
    }
}
