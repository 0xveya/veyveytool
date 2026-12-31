//! Internal decoder state, split cleanly into:
//! - `Rav1dState`: small persistent per-stream state (`seq_hdr`, `refs[8]`, `cdf[8]`)
//! - `Scratch`: shared per-frame scratch (`Rav1dFrameData` + `Rav1dTaskContext`),
//!   reused across every emote and still decode so it stays hot in L2 cache and
//!   adds 0 bytes per playing emote.
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
use std::cell::{Cell, RefCell};
use std::ffi::{c_int, c_uint};
use std::ops::{Deref, Range, RangeFrom, RangeTo};
use std::sync::Arc;

use super::align::{Align16, Align32, Align64, AlignedVec2, AlignedVec64};
use super::bitdepth::{BitDepth, BitDepth8};
use super::cdef::Rav1dCdefDSPContext;
use super::cdf::{CdfContext, CdfThreadContext};
use super::compat::EnumCount as _;
use super::disjoint_mut::{DisjointMut, DisjointMutArcSlice};
use super::env::BlockContext;
use super::headers::{
    Rav1dDataProps, Rav1dDecodeFrameType, Rav1dFrameHeader, Rav1dInloopFilterType,
    Rav1dSequenceHeader, Rav1dWarpedMotionParams,
};
use super::ipred::Rav1dIntraPredDSPContext;
use super::itx::Rav1dInvTxfmDSPContext;
use super::levels::{Av1Block, Filter2d, SegmentId, TxfmType};
use super::lf_mask::{Av1Filter, Av1FilterLUT, Av1Restoration, Av1RestorationUnit};
use super::loopfilter::Rav1dLoopFilterDSPContext;
use super::looprestoration::Rav1dLoopRestorationDSPContext;
use super::lr_apply::LrRestorePlanes;
use super::mc::Rav1dMCDSPContext;
use super::msac::MsacContext;
use super::picture::{PictureFlags, Rav1dPicture, Rav1dThreadPicture};
use super::recon::{
    BackupIpredEdgeFn, CopyPalBlockFn, FilterSbrowFn, ReadCoefBlocksFn, ReadPalPlaneFn,
    ReadPalUVFn, ReconBInterFn, ReconBIntraFn, rav1d_backup_ipred_edge, rav1d_copy_pal_block_uv,
    rav1d_copy_pal_block_y, rav1d_filter_sbrow, rav1d_filter_sbrow_cdef,
    rav1d_filter_sbrow_deblock_cols, rav1d_filter_sbrow_deblock_rows, rav1d_filter_sbrow_lr,
    rav1d_filter_sbrow_resize, rav1d_read_coef_blocks, rav1d_read_pal_plane, rav1d_read_pal_uv,
    rav1d_recon_b_inter, rav1d_recon_b_intra,
};
use super::refmvs::{Rav1dRefmvsDSPContext, RefMvsFrame, RefMvsTemporalBlock, RefmvsTile};

/// Zero-copy shared byte slice backed by `Arc<[u8]>` (e.g. `Avif::file`).
#[derive(Clone)]
pub struct CArc {
    pub(crate) buf: Arc<[u8]>,
    pub(crate) range: Range<usize>,
}

impl CArc {
    pub fn from_arc(buf: Arc<[u8]>, range: Range<usize>) -> Self {
        let start = range.start.min(buf.len());
        let end = range.end.min(buf.len()).max(start);
        Self {
            buf,
            range: start..end,
        }
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.range.len()
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.range.is_empty()
    }

    #[inline(always)]
    pub fn slice_in_place_from(&mut self, r: RangeFrom<usize>) {
        self.range.start = (self.range.start + r.start).min(self.range.end);
    }

    #[inline(always)]
    pub fn slice_in_place_to(&mut self, r: RangeTo<usize>) {
        self.range.end = (self.range.start + r.end).min(self.range.end);
    }

    #[inline(always)]
    pub fn split_at(self, mid: usize) -> (Self, Self) {
        let split = (self.range.start + mid).min(self.range.end);
        let left = Self {
            buf: self.buf.clone(),
            range: self.range.start..split,
        };
        let right = Self {
            buf: self.buf,
            range: split..self.range.end,
        };
        (left, right)
    }
}

impl Deref for CArc {
    type Target = [u8];

    #[inline(always)]
    fn deref(&self) -> &[u8] {
        &self.buf[self.range.clone()]
    }
}

#[derive(Clone, Default)]
pub struct Rav1dData {
    pub data: Option<CArc>,
    pub m: Rav1dDataProps,
}

#[derive(Default)]
pub struct Rav1dTileGroupHeader {
    pub start: c_int,
    pub end: c_int,
}

#[derive(Default)]
pub struct Rav1dTileGroup {
    pub data: Rav1dData,
    pub hdr: Rav1dTileGroupHeader,
}

pub(crate) struct Rav1dBitDepthDSPContext {
    pub ipred: Rav1dIntraPredDSPContext,
    pub mc: Rav1dMCDSPContext,
    pub itx: Rav1dInvTxfmDSPContext,
    pub lf: Rav1dLoopFilterDSPContext,
    pub cdef: Rav1dCdefDSPContext,
    pub lr: Rav1dLoopRestorationDSPContext,
}

impl Rav1dBitDepthDSPContext {
    pub const BPC8: Self = Self {
        ipred: Rav1dIntraPredDSPContext::new(),
        mc: Rav1dMCDSPContext::new(),
        itx: Rav1dInvTxfmDSPContext::new(),
        lf: Rav1dLoopFilterDSPContext::new(),
        cdef: Rav1dCdefDSPContext::new(),
        lr: Rav1dLoopRestorationDSPContext::new(),
    };
}

impl Default for &'static Rav1dBitDepthDSPContext {
    fn default() -> Self {
        &Rav1dBitDepthDSPContext::BPC8
    }
}

pub struct Rav1dDSPContext {
    pub refmvs: Rav1dRefmvsDSPContext,
    pub pal: super::pal::Rav1dPalDSPContext,
}

impl Rav1dDSPContext {
    pub const INSTANCE: Self = Self {
        refmvs: Rav1dRefmvsDSPContext::new(),
        pal: super::pal::Rav1dPalDSPContext::new(),
    };
}

#[derive(Default)]
pub(crate) struct Rav1dContextRefs {
    pub p: Rav1dThreadPicture,
    pub segmap: Option<DisjointMutArcSlice<SegmentId>>,
    pub refmvs: Option<DisjointMutArcSlice<RefMvsTemporalBlock>>,
    pub refpoc: [c_uint; 7],
}

impl Rav1dContextRefs {
    /// What it takes, with the probabilities that are kept beside it.
    pub(crate) fn bytes(&self) -> usize {
        let planes = self.p.p.data.iter().flat_map(|data| &data.data);
        let segments = self.segmap.as_ref().map_or(0, |map| map.inner.len());
        let motion = self.refmvs.as_ref().map_or(0, |mvs| mvs.inner.len());
        planes.map(|plane| plane.byte_len()).sum::<usize>()
            + segments * size_of::<SegmentId>()
            + motion * size_of::<RefMvsTemporalBlock>()
            + size_of::<CdfContext>()
    }
}

/// Persistent per-stream AV1 state (kept in each playing `Frames`).
#[derive(Default)]
pub struct Rav1dState {
    pub(crate) tiles: Vec<Rav1dTileGroup>,
    pub(crate) n_tiles: c_int,
    /// Frames in the packet so far.
    pub(crate) n_coded: u32,
    pub(crate) seq_hdr: Option<Arc<Rav1dSequenceHeader>>,
    pub(crate) frame_hdr: Option<Arc<Rav1dFrameHeader>>,
    pub(crate) in_0: Rav1dData,
    pub(crate) out: Rav1dThreadPicture,
    pub(crate) refs: [Rav1dContextRefs; 8],
    pub(crate) cdf: [CdfThreadContext; 8],
    pub(crate) operating_point_idc: c_uint,
    pub(crate) max_spatial_id: u8,
    pub(crate) frame_flags: PictureFlags,
}

/// Shared single-threaded decode scratch, borrowed only during a single
/// `decode_packet` call and shared across all emotes and stills.
pub struct Scratch {
    pub(crate) fc: Rav1dFrameContext,
    pub(crate) tc: Box<Rav1dTaskContext>,
}

impl Default for Scratch {
    fn default() -> Self {
        Self::new()
    }
}

impl Scratch {
    pub fn new() -> Self {
        let mut fc = Rav1dFrameContext::default();
        fc.data.borrow_mut().lf.last_sharpness = u8::MAX;
        Self {
            fc,
            tc: Box::new(Rav1dTaskContext::new()),
        }
    }
}

/// Lightweight handle passed into the ported `obu` / `decode` / `recon` routines,
/// borrowing the shared [`Scratch`] and static DSP tables.
pub struct Rav1dContext<'a> {
    pub(crate) fc: &'a Rav1dFrameContext,
    pub(crate) tc: &'a RefCell<Box<Rav1dTaskContext>>,
    pub dsp: &'static Rav1dDSPContext,
    /// The most pixels a frame is wide and high.
    pub(crate) limit: [u32; 2],
    pub(crate) operating_point: u8,
    pub(crate) all_layers: bool,
    pub(crate) strict_std_compliance: bool,
    pub(crate) output_invisible_frames: bool,
    pub(crate) inloop_filters: Rav1dInloopFilterType,
    pub(crate) decode_frame_type: Rav1dDecodeFrameType,
}

#[derive(Default)]
pub struct ScalableMotionParams {
    pub scale: c_int,
    pub step: c_int,
}

pub(crate) struct Rav1dFrameContextBdFn {
    pub recon_b_intra: ReconBIntraFn,
    pub recon_b_inter: ReconBInterFn,
    pub filter_sbrow: FilterSbrowFn,
    pub filter_sbrow_deblock_cols: FilterSbrowFn,
    pub filter_sbrow_deblock_rows: FilterSbrowFn,
    pub filter_sbrow_cdef: FilterSbrowFn,
    pub filter_sbrow_resize: FilterSbrowFn,
    pub filter_sbrow_lr: FilterSbrowFn,
    pub backup_ipred_edge: BackupIpredEdgeFn,
    pub read_coef_blocks: ReadCoefBlocksFn,
    pub copy_pal_block_y: CopyPalBlockFn,
    pub copy_pal_block_uv: CopyPalBlockFn,
    pub read_pal_plane: ReadPalPlaneFn,
    pub read_pal_uv: ReadPalUVFn,
}

impl Rav1dFrameContextBdFn {
    pub const BPC8: Self = Self {
        recon_b_inter: rav1d_recon_b_inter::<BitDepth8>,
        recon_b_intra: rav1d_recon_b_intra::<BitDepth8>,
        filter_sbrow: rav1d_filter_sbrow::<BitDepth8>,
        filter_sbrow_deblock_cols: rav1d_filter_sbrow_deblock_cols::<BitDepth8>,
        filter_sbrow_deblock_rows: rav1d_filter_sbrow_deblock_rows::<BitDepth8>,
        filter_sbrow_cdef: rav1d_filter_sbrow_cdef::<BitDepth8>,
        filter_sbrow_resize: rav1d_filter_sbrow_resize::<BitDepth8>,
        filter_sbrow_lr: rav1d_filter_sbrow_lr::<BitDepth8>,
        backup_ipred_edge: rav1d_backup_ipred_edge::<BitDepth8>,
        read_coef_blocks: rav1d_read_coef_blocks::<BitDepth8>,
        copy_pal_block_y: rav1d_copy_pal_block_y::<BitDepth8>,
        copy_pal_block_uv: rav1d_copy_pal_block_uv::<BitDepth8>,
        read_pal_plane: rav1d_read_pal_plane::<BitDepth8>,
        read_pal_uv: rav1d_read_pal_uv::<BitDepth8>,
    };
}

#[derive(Clone, Copy, Default)]
pub struct CodedBlockInfo(i16);

impl CodedBlockInfo {
    const TXTP_BITS: u8 = 4;

    pub const fn eob(&self) -> i16 {
        self.0 >> Self::TXTP_BITS
    }

    pub const fn txtp(&self) -> TxfmType {
        (self.0 & ((1 << Self::TXTP_BITS) - 1)) as TxfmType
    }

    pub const fn new(eob: i16, txtp: TxfmType) -> Self {
        Self((eob << Self::TXTP_BITS) | (txtp as i16))
    }
}

#[derive(Default)]
pub(crate) struct TxLpfRightEdge {
    inner: DisjointMut<Vec<u8>>,
}

impl TxLpfRightEdge {
    pub fn resize(&mut self, right_edge_size: usize, value: u8) {
        self.inner.resize(right_edge_size * 32 * 2, value);
    }

    pub fn get<'a>(
        &'a self,
        index_y: Range<usize>,
        index_uv: Range<usize>,
    ) -> (
        impl 'a + Deref<Target = [u8]>,
        impl 'a + Deref<Target = [u8]>,
    ) {
        let mid = self.inner.len() / 2;
        assert!(index_y.end <= mid);
        let (uv_start, uv_end) = (index_uv.start + mid, index_uv.end + mid);
        (
            self.inner.index(index_y),
            self.inner.index(uv_start..uv_end),
        )
    }

    pub fn copy_from_slice_y(&self, index: Range<usize>, src: &[u8]) {
        self.inner.index_mut(index).copy_from_slice(src);
    }

    pub fn copy_from_slice_uv(&self, index: Range<usize>, src: &[u8]) {
        let mid = self.inner.len() / 2;
        self.inner
            .index_mut(index.start + mid..index.end + mid)
            .copy_from_slice(src);
    }
}

#[derive(Default)]
pub struct Rav1dFrameContextLf {
    pub level: DisjointMut<AlignedVec2<u8>>,
    pub mask: Vec<Av1Filter>,
    pub lr_mask: Vec<Av1Restoration>,
    pub lim_lut: Align16<Av1FilterLUT>,
    pub lvl: [Align16<[[[u8; 2]; 8]; 4]>; 8],
    pub last_sharpness: u8,
    pub tx_lpf_right_edge: TxLpfRightEdge,
    pub cdef_line_buf: DisjointMut<AlignedVec64<u8>>,
    pub lr_line_buf: DisjointMut<AlignedVec64<u8>>,
    pub cdef_line: [[usize; 3]; 2],
    pub cdef_lpf_line: [usize; 3],
    pub lr_lpf_line: [usize; 3],
    pub start_of_tile_row: Vec<u8>,
    pub restore_planes: LrRestorePlanes,
}

#[derive(Default)]
pub(crate) struct Rav1dFrameContext {
    pub data: RefCell<Rav1dFrameData>,
    pub in_cdf: RefCell<CdfThreadContext>,
    pub update_set: Cell<bool>,
}

impl Rav1dFrameContext {
    pub fn in_cdf(&self) -> std::cell::Ref<'_, CdfThreadContext> {
        self.in_cdf.borrow()
    }
}

#[derive(Default)]
pub struct Pal {
    data: DisjointMut<Vec<[[u8; 8]; 3]>>,
}

impl Pal {
    pub fn resize(&mut self, n: usize) {
        self.data.resize(n, [[0; 8]; 3]);
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn index<BD: BitDepth>(&self, index: usize) -> std::cell::Ref<'_, [[BD::Pixel; 8]; 3]> {
        std::cell::Ref::map(self.data.index_elem(index), |p| BD::from_pal_ref(p))
    }
    pub fn index_mut<BD: BitDepth>(
        &self,
        index: usize,
    ) -> std::cell::RefMut<'_, [[BD::Pixel; 8]; 3]> {
        std::cell::RefMut::map(self.data.index_elem_mut(index), |p| BD::from_pal_mut(p))
    }
}

#[derive(Default)]
pub struct Rav1dFrameContextFrameThread {
    pub next_tile_row: [Cell<i32>; 2],
    pub b: DisjointMut<Vec<Av1Block>>,
    pub cbi: Vec<Cell<CodedBlockInfo>>,
    pub pal: Pal,
    pub pal_idx: DisjointMut<AlignedVec64<u8>>,
    pub cf: DisjointMut<Vec<i16>>,
    pub tile_start_off: Vec<u32>,
}

#[derive(Default)]
pub struct Rav1dTileStateFrameThread {
    pub pal_idx: Cell<u32>,
    pub cbi_idx: Cell<u32>,
    pub cf: Cell<u32>,
}

#[derive(Default)]
pub struct Rav1dTaskContextFrameThread {
    pub pass: c_int,
}

#[derive(Default)]
pub(crate) struct Rav1dFrameData {
    pub seq_hdr: Option<Arc<Rav1dSequenceHeader>>,
    pub frame_hdr: Option<Arc<Rav1dFrameHeader>>,
    pub refp: [Rav1dThreadPicture; 7],
    pub cur: Rav1dPicture,
    pub sr_cur: Rav1dThreadPicture,
    pub mvs: Option<DisjointMutArcSlice<RefMvsTemporalBlock>>,
    pub ref_mvs: [Option<DisjointMutArcSlice<RefMvsTemporalBlock>>; 7],
    pub cur_segmap: Option<DisjointMutArcSlice<SegmentId>>,
    pub prev_segmap: Option<DisjointMutArcSlice<SegmentId>>,
    pub refpoc: [c_uint; 7],
    pub refrefpoc: [[c_uint; 7]; 7],
    pub gmv_warp_allowed: [u8; 7],
    pub out_cdf: CdfThreadContext,
    pub tiles: Vec<Rav1dTileGroup>,
    pub svc: [[ScalableMotionParams; 2]; 7],
    pub resize_step: [c_int; 2],
    pub resize_start: [c_int; 2],
    pub ts: Vec<Rav1dTileState>,
    pub dsp: &'static Rav1dBitDepthDSPContext,
    pub ipred_edge: DisjointMut<AlignedVec64<u8>>,
    pub ipred_edge_off: usize,
    pub b4_stride: isize,
    pub w4: c_int,
    pub h4: c_int,
    pub bw: c_int,
    pub bh: c_int,
    pub sb128w: c_int,
    pub sb128h: c_int,
    pub sbh: c_int,
    pub sb_shift: c_int,
    pub sb_step: c_int,
    pub sr_sb128w: c_int,
    pub dq: [[[Cell<u16>; 2]; 3]; SegmentId::COUNT],
    pub qm: [[Option<&'static [u8]>; 3]; 19],
    pub a: Vec<BlockContext>,
    pub rf: RefMvsFrame,
    pub jnt_weights: [[u8; 7]; 7],
    pub bitdepth_max: c_int,
    pub frame_thread: Rav1dFrameContextFrameThread,
    pub lf: Rav1dFrameContextLf,
    pub lowest_pixel_mem: DisjointMut<Vec<[[c_int; 2]; 7]>>,
}

impl Rav1dFrameData {
    #[inline(always)]
    pub fn bd_fn(&self) -> &'static Rav1dFrameContextBdFn {
        &Rav1dFrameContextBdFn::BPC8
    }

    #[inline(always)]
    pub fn frame_hdr(&self) -> &Rav1dFrameHeader {
        self.frame_hdr.as_ref().unwrap()
    }

    #[inline(always)]
    pub fn seq_hdr(&self) -> &Rav1dSequenceHeader {
        self.seq_hdr.as_ref().unwrap()
    }
}

#[derive(Default)]
pub struct Rav1dTileStateTiling {
    pub col_start: i32,
    pub col_end: i32,
    pub row_start: i32,
    pub row_end: i32,
    pub col: i32,
    pub row: i32,
}

#[derive(Default)]
#[repr(align(32))]
pub struct Rav1dTileStateContext {
    pub cdf: CdfContext,
    pub msac: MsacContext,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum TileStateRef {
    #[default]
    Frame,
    Local,
}

#[derive(Default)]
#[repr(align(32))]
pub struct Rav1dTileState {
    pub context: RefCell<Rav1dTileStateContext>,
    pub tiling: Rav1dTileStateTiling,
    pub frame_thread: [Rav1dTileStateFrameThread; 2],
    pub dqmem: [[[Cell<u16>; 2]; 3]; SegmentId::COUNT],
    pub dq: Cell<TileStateRef>,
    pub last_qidx: Cell<u8>,
    pub last_delta_lf: Cell<[i8; 4]>,
    pub lflvlmem: RefCell<[Align16<[[[u8; 2]; 8]; 4]>; 8]>,
    pub lflvl: Cell<TileStateRef>,
    pub lr_ref: RefCell<[Av1RestorationUnit; 3]>,
    pub lowest_pixel: usize,
}

pub const CF_LEN: usize = 32 * 32;

/// 8-bit transform coefficient scratch (`i16[1024]`, 2 KiB).
#[repr(align(64))]
pub struct Cf([i16; CF_LEN]);

impl Default for Cf {
    fn default() -> Self {
        Self([0; CF_LEN])
    }
}

impl Cf {
    #[inline(always)]
    pub fn select_mut<BD: BitDepth>(&mut self) -> &mut [BD::Coef; CF_LEN] {
        BD::from_i16_array_mut(&mut self.0)
    }
}

/// 8-bit palette scratch `[2 a/l][32 bx/y4][3 plane][8 palette_idx]`.
pub struct AlPal([[[[u8; 8]; 3]; 32]; 2]);

impl Default for AlPal {
    fn default() -> Self {
        Self([[[[0; 8]; 3]; 32]; 2])
    }
}

impl AlPal {
    #[inline(always)]
    pub fn select<BD: BitDepth>(&self) -> &[[[[BD::Pixel; 8]; 3]; 32]; 2] {
        BD::from_al_pal_ref(&self.0)
    }

    #[inline(always)]
    pub fn select_mut<BD: BitDepth>(&mut self) -> &mut [[[[BD::Pixel; 8]; 3]; 32]; 2] {
        BD::from_al_pal_mut(&mut self.0)
    }
}

pub const SCRATCH_COMPINTER_LEN: usize = 128 * 128;
pub const SCRATCH_EMU_EDGE_LEN: usize = 320 * (256 + 7);
pub const SCRATCH_LAP_LEN: usize = 128 * 32;
pub const SCRATCH_AC_TXTP_LEN: usize = 32 * 32;
pub const SCRATCH_EDGE_LEN: usize = 257;

#[repr(align(64))]
pub struct ScratchEmuEdge(pub [u8; SCRATCH_EMU_EDGE_LEN]);

impl Default for ScratchEmuEdge {
    fn default() -> Self {
        Self([0; SCRATCH_EMU_EDGE_LEN])
    }
}

impl ScratchEmuEdge {
    #[inline(always)]
    pub fn buf_mut<BD: BitDepth>(&mut self) -> &mut [BD::Pixel; SCRATCH_EMU_EDGE_LEN] {
        BD::from_u8_array_mut(&mut self.0)
    }
}

#[repr(align(64))]
pub struct ScratchLap(pub [u8; SCRATCH_LAP_LEN]);

impl Default for ScratchLap {
    fn default() -> Self {
        Self([0; SCRATCH_LAP_LEN])
    }
}

impl ScratchLap {
    #[inline(always)]
    pub fn buf_mut<BD: BitDepth>(&mut self) -> &mut [BD::Pixel; SCRATCH_LAP_LEN] {
        BD::from_u8_array_mut(&mut self.0)
    }
}

#[repr(align(64))]
pub struct ScratchCompinter {
    pub compinter: [[i16; SCRATCH_COMPINTER_LEN]; 2],
    pub seg_mask: [u8; 128 * 128],
}

impl Default for ScratchCompinter {
    fn default() -> Self {
        Self {
            compinter: [[0; SCRATCH_COMPINTER_LEN]; 2],
            seg_mask: [0; 128 * 128],
        }
    }
}

#[repr(align(64))]
#[derive(Default)]
pub struct ScratchLapInter {
    pub compinter: ScratchCompinter,
    pub lap: ScratchLap,
}

impl ScratchLapInter {
    #[inline(always)]
    pub fn lap_mut<BD: BitDepth>(&mut self) -> &mut [BD::Pixel; SCRATCH_LAP_LEN] {
        self.lap.buf_mut::<BD>()
    }

    #[inline(always)]
    pub fn inter_mut(&mut self) -> &mut ScratchCompinter {
        &mut self.compinter
    }
}

#[repr(align(64))]
#[derive(Default)]
pub struct ScratchInter {
    pub lap_inter: ScratchLapInter,
    pub emu_edge: ScratchEmuEdge,
}

pub struct ScratchAcTxtpMap {
    pub ac: Align64<[i16; SCRATCH_AC_TXTP_LEN]>,
    pub txtp_map: Align64<[TxfmType; SCRATCH_AC_TXTP_LEN]>,
}

impl Default for ScratchAcTxtpMap {
    fn default() -> Self {
        Self {
            ac: Align64([0; SCRATCH_AC_TXTP_LEN]),
            txtp_map: Align64([0; SCRATCH_AC_TXTP_LEN]),
        }
    }
}

impl ScratchAcTxtpMap {
    #[inline(always)]
    pub fn ac_mut(&mut self) -> &mut [i16; SCRATCH_AC_TXTP_LEN] {
        &mut self.ac.0
    }

    #[inline(always)]
    pub fn txtp_map(&self) -> &[TxfmType; SCRATCH_AC_TXTP_LEN] {
        &self.txtp_map.0
    }

    #[inline(always)]
    pub fn txtp_map_mut(&mut self) -> &mut [TxfmType; SCRATCH_AC_TXTP_LEN] {
        &mut self.txtp_map.0
    }
}

#[repr(align(64))]
pub struct ScratchInterIntraBuf(pub [u8; 64 * 64]);

impl Default for ScratchInterIntraBuf {
    fn default() -> Self {
        Self([0; 64 * 64])
    }
}

impl ScratchInterIntraBuf {
    #[inline(always)]
    pub fn buf<BD: BitDepth>(&self) -> &[BD::Pixel; 64 * 64] {
        BD::from_u8_array_ref(&self.0)
    }
    #[inline(always)]
    pub fn buf_mut<BD: BitDepth>(&mut self) -> &mut [BD::Pixel; 64 * 64] {
        BD::from_u8_array_mut(&mut self.0)
    }
}

#[repr(align(32))]
pub struct ScratchEdge(pub [u8; SCRATCH_EDGE_LEN]);

impl Default for ScratchEdge {
    fn default() -> Self {
        Self([0; SCRATCH_EDGE_LEN])
    }
}

impl ScratchEdge {
    #[inline(always)]
    pub fn buf<BD: BitDepth>(&self) -> &[BD::Pixel; SCRATCH_EDGE_LEN] {
        BD::from_u8_array_ref(&self.0)
    }
    #[inline(always)]
    pub fn buf_mut<BD: BitDepth>(&mut self) -> &mut [BD::Pixel; SCRATCH_EDGE_LEN] {
        BD::from_u8_array_mut(&mut self.0)
    }
}

pub struct ScratchPalBuf(pub [[u8; 8]; 3]);

impl Default for ScratchPalBuf {
    fn default() -> Self {
        Self([[0; 8]; 3])
    }
}

impl ScratchPalBuf {
    #[inline(always)]
    pub fn buf<BD: BitDepth>(&self) -> &[[BD::Pixel; 8]; 3] {
        BD::from_pal_ref(&self.0)
    }
    #[inline(always)]
    pub fn buf_mut<BD: BitDepth>(&mut self) -> &mut [[BD::Pixel; 8]; 3] {
        BD::from_pal_mut(&mut self.0)
    }
}

#[derive(Default)]
pub struct ScratchInterIntraEdgePal {
    pub interintra: ScratchInterIntraBuf,
    pub edge: ScratchEdge,
    pub pal: ScratchPalBuf,
}

pub struct ScratchPal {
    pub pal_order: [[u8; 8]; 64],
    pub pal_ctx: [u8; 64],
}

impl Default for ScratchPal {
    fn default() -> Self {
        Self {
            pal_order: [[0; 8]; 64],
            pal_ctx: [0; 64],
        }
    }
}

pub struct ScratchLevelsPal {
    pub levels: [u8; 32 * 34],
    pub pal: ScratchPal,
}

impl Default for ScratchLevelsPal {
    fn default() -> Self {
        Self {
            levels: [0; 32 * 34],
            pal: ScratchPal::default(),
        }
    }
}

impl ScratchLevelsPal {
    #[inline(always)]
    pub fn levels_mut(&mut self) -> &mut [u8; 32 * 34] {
        &mut self.levels
    }

    #[inline(always)]
    pub fn pal_mut(&mut self) -> &mut ScratchPal {
        &mut self.pal
    }
}

pub struct ScratchInterIntra {
    pub ac_txtp_map: ScratchAcTxtpMap,
    pub pal_idx_y: [u8; 32 * 64],
    pub pal_idx_uv: [u8; 64 * 64],
    pub interintra_edge_pal: ScratchInterIntraEdgePal,
    pub levels_pal: ScratchLevelsPal,
}

impl Default for ScratchInterIntra {
    fn default() -> Self {
        Self {
            ac_txtp_map: Default::default(),
            pal_idx_y: [0; 32 * 64],
            pal_idx_uv: [0; 64 * 64],
            interintra_edge_pal: Default::default(),
            levels_pal: Default::default(),
        }
    }
}

#[derive(Default)]
pub struct TaskContextScratch {
    pub inter: ScratchInter,
    pub inter_intra: ScratchInterIntra,
}

impl TaskContextScratch {
    #[inline(always)]
    pub fn inter_mut(&mut self) -> &mut ScratchInter {
        &mut self.inter
    }

    #[inline(always)]
    pub fn inter_intra(&self) -> &ScratchInterIntra {
        &self.inter_intra
    }

    #[inline(always)]
    pub fn inter_intra_mut(&mut self) -> &mut ScratchInterIntra {
        &mut self.inter_intra
    }
}

#[derive(Clone, Copy, Default)]
pub struct Bxy {
    pub x: c_int,
    pub y: c_int,
}

pub(crate) struct Rav1dTaskContext {
    pub ts: usize,
    pub b: Bxy,
    pub l: BlockContext,
    pub a: usize,
    pub rt: RefmvsTile,
    pub cf: Cf,
    pub al_pal: AlPal,
    pub pal_sz_uv: [[u8; 32]; 2],
    pub scratch: TaskContextScratch,
    pub warpmv: Rav1dWarpedMotionParams,
    pub lf_mask: Option<usize>,
    pub top_pre_cdef_toggle: c_int,
    pub cur_sb_cdef_idx: usize,
    pub tl_4x4_filter: Filter2d,
    pub frame_thread: Rav1dTaskContextFrameThread,
}

impl Rav1dTaskContext {
    pub(crate) fn new() -> Self {
        Self {
            ts: 0,
            b: Bxy::default(),
            l: BlockContext::default(),
            a: 0,
            rt: RefmvsTile::default(),
            cf: Cf::default(),
            al_pal: AlPal::default(),
            pal_sz_uv: Default::default(),
            scratch: TaskContextScratch::default(),
            warpmv: Rav1dWarpedMotionParams::default(),
            lf_mask: None,
            top_pre_cdef_toggle: 0,
            cur_sb_cdef_idx: 0,
            tl_4x4_filter: Filter2d::default(),
            frame_thread: Rav1dTaskContextFrameThread::default(),
        }
    }
}
