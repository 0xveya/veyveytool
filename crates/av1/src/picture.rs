//! Compact, safe, 8-bit-only AV1 picture storage (no 128x128 over-padding,
//! no `MemPool`, zero `unsafe`).
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
use std::array;
use std::cell::{Ref, RefCell, RefMut};
use std::ffi::c_int;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use super::bitdepth::BitDepth;
use super::compat::bitflags;
use super::compat::strided::Strided;
use super::compat::with_offset::WithOffset;
use super::disjoint_mut::{SliceBounds, SyncAllGuard, SyncAllMutGuard, SyncDisjointMut};
use super::error::Rav1dResult;
use super::headers::{Rav1dFrameHeader, Rav1dPixelLayout, Rav1dSequenceHeader};

bitflags! {
    #[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct PictureFlags: u8 {
        const NEW_SEQUENCE = 1 << 0;
        const NEW_OP_PARAMS_INFO = 1 << 1;
        const NEW_TEMPORAL_UNIT = 1 << 2;
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Rav1dPictureParameters {
    pub w: c_int,
    pub h: c_int,
    pub layout: Rav1dPixelLayout,
    pub bpc: c_int,
}

impl Rav1dPictureParameters {
    /// Compact plane sizes aligned to the largest block that can be decoded
    /// along each axis, avoiding rav1d's unconditional 128x128 padding on
    /// small emotes while guaranteeing all overhanging edge blocks fit.
    ///
    /// When `sb128` is set and either dimension exceeds 64, a `128x128`
    /// superblock can choose `PARTITION_H` (`128x64`) or `PARTITION_V`
    /// (`64x128`), so the shorter axis must still be at least 64 pixels tall
    /// or wide.
    pub fn compact_strides_and_lens(&self, sb128: bool) -> ([isize; 2], [usize; 2]) {
        let sb: usize = if sb128 { 128 } else { 64 };
        let min_axis: usize = if sb128 && (self.w > 64 || self.h > 64) {
            64
        } else {
            32
        };
        let align_axis = |n: usize| -> usize {
            if n <= min_axis {
                min_axis
            } else if n <= 64 {
                64
            } else {
                n.next_multiple_of(sb)
            }
        };
        let w = align_axis(self.w as usize);
        let h = align_axis(self.h as usize);
        let has_chroma = self.layout != Rav1dPixelLayout::I400;
        let ss_hor = usize::from(self.layout != Rav1dPixelLayout::I444);
        let ss_ver = usize::from(self.layout == Rav1dPixelLayout::I420);
        let y_stride = w as isize;
        let uv_stride = if has_chroma {
            (w >> ss_hor) as isize
        } else {
            0
        };
        let y_sz = (y_stride as usize) * h;
        let uv_sz = (uv_stride as usize) * (h >> ss_ver);
        ([y_stride, uv_stride], [y_sz, uv_sz])
    }

    /// What one of this size takes at most while it's a reference.
    pub(crate) fn reference_bytes(&self) -> usize {
        let (_, [luma, chroma]) = self.compact_strides_and_lens(true);
        // A segment for every 4x4 pixels, and a motion vector for every 8x8.
        let blocks = |side| {
            (self.w as usize).next_multiple_of(128) / side
                * ((self.h as usize).next_multiple_of(128) / side)
        };
        luma + 2 * chroma
            + blocks(4) * size_of::<super::levels::SegmentId>()
            + blocks(8) * size_of::<super::refmvs::RefMvsTemporalBlock>()
            + size_of::<super::cdf::CdfContext>()
    }
}

pub struct Rav1dPictureDataComponent {
    pub(crate) data: SyncDisjointMut<Vec<u8>>,
    stride: isize,
}

impl Strided for Rav1dPictureDataComponent {
    #[inline(always)]
    fn stride(&self) -> isize {
        self.stride
    }
}

pub enum PlaneAllGuard<'a> {
    Pic(SyncAllGuard<'a, Vec<u8>>),
    Buf(Ref<'a, &'a mut [u8]>),
}

impl Deref for PlaneAllGuard<'_> {
    type Target = [u8];
    #[inline(always)]
    fn deref(&self) -> &[u8] {
        match self {
            Self::Pic(g) => g,
            Self::Buf(g) => g,
        }
    }
}

pub enum PlaneAllMutGuard<'a> {
    Pic(SyncAllMutGuard<'a, Vec<u8>>),
    Buf(RefMut<'a, &'a mut [u8]>),
}

impl Deref for PlaneAllMutGuard<'_> {
    type Target = [u8];
    #[inline(always)]
    fn deref(&self) -> &[u8] {
        match self {
            Self::Pic(g) => g,
            Self::Buf(g) => g,
        }
    }
}

impl DerefMut for PlaneAllMutGuard<'_> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [u8] {
        match self {
            Self::Pic(g) => g,
            Self::Buf(g) => g,
        }
    }
}

pub struct PlaneElemGuard<'a, BD: BitDepth> {
    guard: PlaneAllGuard<'a>,
    index: usize,
    _bd: PhantomData<BD>,
}

impl<BD: BitDepth> Deref for PlaneElemGuard<'_, BD> {
    type Target = BD::Pixel;
    #[inline(always)]
    fn deref(&self) -> &BD::Pixel {
        BD::from_u8_ref(&self.guard[self.index])
    }
}

pub struct PlaneElemMutGuard<'a, BD: BitDepth> {
    guard: PlaneAllMutGuard<'a>,
    index: usize,
    _bd: PhantomData<BD>,
}

impl<BD: BitDepth> Deref for PlaneElemMutGuard<'_, BD> {
    type Target = BD::Pixel;
    #[inline(always)]
    fn deref(&self) -> &BD::Pixel {
        BD::from_u8_ref(&self.guard[self.index])
    }
}

impl<BD: BitDepth> DerefMut for PlaneElemMutGuard<'_, BD> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut BD::Pixel {
        BD::from_u8_mut(&mut self.guard[self.index])
    }
}

pub struct PlaneSliceGuard<'a, BD: BitDepth, I: SliceBounds<u8, Output = [u8]>> {
    guard: PlaneAllGuard<'a>,
    bounds: I,
    _bd: PhantomData<BD>,
}

impl<BD: BitDepth, I: SliceBounds<u8, Output = [u8]> + Clone> Deref for PlaneSliceGuard<'_, BD, I> {
    type Target = [BD::Pixel];
    #[inline(always)]
    fn deref(&self) -> &[BD::Pixel] {
        BD::from_u8_slice(self.bounds.clone().index_slice(&self.guard))
    }
}

pub struct PlaneSliceMutGuard<'a, BD: BitDepth, I: SliceBounds<u8, Output = [u8]>> {
    guard: PlaneAllMutGuard<'a>,
    bounds: I,
    _bd: PhantomData<BD>,
}

impl<BD: BitDepth, I: SliceBounds<u8, Output = [u8]> + Clone> Deref
    for PlaneSliceMutGuard<'_, BD, I>
{
    type Target = [BD::Pixel];
    #[inline(always)]
    fn deref(&self) -> &[BD::Pixel] {
        BD::from_u8_slice(self.bounds.clone().index_slice(&self.guard))
    }
}

impl<BD: BitDepth, I: SliceBounds<u8, Output = [u8]> + Clone> DerefMut
    for PlaneSliceMutGuard<'_, BD, I>
{
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [BD::Pixel] {
        BD::from_u8_slice_mut(self.bounds.clone().index_slice_mut(&mut self.guard))
    }
}

impl Rav1dPictureDataComponent {
    pub fn new(buf: Vec<u8>, stride: isize) -> Self {
        Self {
            data: SyncDisjointMut::new(buf),
            stride,
        }
    }

    #[inline(always)]
    pub fn byte_len(&self) -> usize {
        self.data.len()
    }

    #[inline(always)]
    pub fn pixel_len<BD: BitDepth>(&self) -> usize {
        self.data.len()
    }

    #[inline(always)]
    pub fn ref_eq(&self, other: &Self) -> bool {
        self.data.ref_eq(&other.data)
    }

    #[inline(always)]
    pub fn pixel_offset<BD: BitDepth>(&self) -> usize {
        0
    }

    #[inline(always)]
    pub fn with_offset<BD: BitDepth>(&self) -> Rav1dPictureDataComponentOffset<'_> {
        Rav1dPictureDataComponentOffset {
            data: PlaneRef::Pic(self),
            offset: 0,
        }
    }

    pub fn copy_from(&self, src: &Self) {
        if self.ref_eq(src) {
            return;
        }
        let mut dst = self.data.borrow_all_mut();
        let src = src.data.borrow_all();
        dst.copy_from_slice(&src);
    }

    #[inline(always)]
    pub fn borrow_all(&self) -> SyncAllGuard<'_, Vec<u8>> {
        self.data.borrow_all()
    }

    #[inline(always)]
    pub fn borrow_all_mut(&self) -> SyncAllMutGuard<'_, Vec<u8>> {
        self.data.borrow_all_mut()
    }

    #[inline(always)]
    pub fn index<BD: BitDepth>(&self, index: usize) -> PlaneElemGuard<'_, BD> {
        PlaneElemGuard {
            guard: PlaneAllGuard::Pic(self.data.borrow_all()),
            index,
            _bd: PhantomData,
        }
    }

    #[inline(always)]
    pub fn index_mut<BD: BitDepth>(&self, index: usize) -> PlaneElemMutGuard<'_, BD> {
        PlaneElemMutGuard {
            guard: PlaneAllMutGuard::Pic(self.data.borrow_all_mut()),
            index,
            _bd: PhantomData,
        }
    }

    #[inline(always)]
    pub fn slice<BD: BitDepth, I: SliceBounds<u8, Output = [u8]> + Clone>(
        &self,
        bounds: I,
    ) -> PlaneSliceGuard<'_, BD, I> {
        PlaneSliceGuard {
            guard: PlaneAllGuard::Pic(self.data.borrow_all()),
            bounds,
            _bd: PhantomData,
        }
    }

    #[inline(always)]
    pub fn slice_mut<BD: BitDepth, I: SliceBounds<u8, Output = [u8]> + Clone>(
        &self,
        bounds: I,
    ) -> PlaneSliceMutGuard<'_, BD, I> {
        PlaneSliceMutGuard {
            guard: PlaneAllMutGuard::Pic(self.data.borrow_all_mut()),
            bounds,
            _bd: PhantomData,
        }
    }
}

/// Safe temporary borrowed scratch slice masquerading as a strided plane
/// (for `emu_edge`, `lap`, and `interintra` buffers in `recon.rs`).
pub struct WrappedPlane<'a> {
    data: RefCell<&'a mut [u8]>,
    stride: isize,
}

impl<'a> WrappedPlane<'a> {
    #[inline(always)]
    pub fn new<BD: BitDepth>(buf: &'a mut [BD::Pixel], stride: usize) -> Self {
        Self {
            data: RefCell::new(BD::to_u8_slice_mut(buf)),
            stride: stride as isize,
        }
    }

    #[inline(always)]
    pub fn as_offset(&'a self, offset: usize) -> Rav1dPictureDataComponentOffset<'a> {
        Rav1dPictureDataComponentOffset {
            data: PlaneRef::Buf(self),
            offset,
        }
    }
}

#[derive(Clone, Copy)]
pub enum PlaneRef<'a> {
    Pic(&'a Rav1dPictureDataComponent),
    Buf(&'a WrappedPlane<'a>),
}

impl Strided for PlaneRef<'_> {
    #[inline(always)]
    fn stride(&self) -> isize {
        match self {
            Self::Pic(p) => p.stride,
            Self::Buf(b) => b.stride,
        }
    }
}

impl<'a> PlaneRef<'a> {
    #[inline(always)]
    pub fn ref_eq(self, other: PlaneRef<'_>) -> bool {
        match (self, other) {
            (PlaneRef::Pic(a), PlaneRef::Pic(b)) => a.ref_eq(b),
            (PlaneRef::Buf(a), PlaneRef::Buf(b)) => {
                std::ptr::eq(a as *const _ as *const (), b as *const _ as *const ())
            }
            _ => false,
        }
    }

    #[inline(always)]
    pub fn borrow_all(&self) -> PlaneAllGuard<'a> {
        match *self {
            Self::Pic(p) => PlaneAllGuard::Pic(p.data.borrow_all()),
            Self::Buf(b) => PlaneAllGuard::Buf(b.data.borrow()),
        }
    }

    #[inline(always)]
    pub fn borrow_all_mut(&self) -> PlaneAllMutGuard<'a> {
        match *self {
            Self::Pic(p) => PlaneAllMutGuard::Pic(p.data.borrow_all_mut()),
            Self::Buf(b) => PlaneAllMutGuard::Buf(b.data.borrow_mut()),
        }
    }

    #[inline(always)]
    pub fn index<BD: BitDepth>(&self, index: usize) -> PlaneElemGuard<'a, BD> {
        PlaneElemGuard {
            guard: self.borrow_all(),
            index,
            _bd: PhantomData,
        }
    }

    #[inline(always)]
    pub fn index_mut<BD: BitDepth>(&self, index: usize) -> PlaneElemMutGuard<'a, BD> {
        PlaneElemMutGuard {
            guard: self.borrow_all_mut(),
            index,
            _bd: PhantomData,
        }
    }

    #[inline(always)]
    pub fn slice<BD: BitDepth, I: SliceBounds<u8, Output = [u8]> + Clone>(
        &self,
        bounds: I,
    ) -> PlaneSliceGuard<'a, BD, I> {
        PlaneSliceGuard {
            guard: self.borrow_all(),
            bounds,
            _bd: PhantomData,
        }
    }

    #[inline(always)]
    pub fn slice_mut<BD: BitDepth, I: SliceBounds<u8, Output = [u8]> + Clone>(
        &self,
        bounds: I,
    ) -> PlaneSliceMutGuard<'a, BD, I> {
        PlaneSliceMutGuard {
            guard: self.borrow_all_mut(),
            bounds,
            _bd: PhantomData,
        }
    }
}

pub type Rav1dPictureDataComponentOffset<'a> = WithOffset<PlaneRef<'a>>;

impl<'a> Rav1dPictureDataComponentOffset<'a> {
    #[inline(always)]
    pub fn index<BD: BitDepth>(&self) -> PlaneElemGuard<'a, BD> {
        self.data.index::<BD>(self.offset)
    }

    #[inline(always)]
    pub fn index_mut<BD: BitDepth>(&self) -> PlaneElemMutGuard<'a, BD> {
        self.data.index_mut::<BD>(self.offset)
    }

    #[inline(always)]
    pub fn slice<BD: BitDepth>(
        &self,
        len: usize,
    ) -> PlaneSliceGuard<'a, BD, (std::ops::RangeFrom<usize>, std::ops::RangeTo<usize>)> {
        self.data.slice::<BD, _>((self.offset.., ..len))
    }

    #[inline(always)]
    pub fn slice_mut<BD: BitDepth>(
        &self,
        len: usize,
    ) -> PlaneSliceMutGuard<'a, BD, (std::ops::RangeFrom<usize>, std::ops::RangeTo<usize>)> {
        self.data.slice_mut::<BD, _>((self.offset.., ..len))
    }
}

pub struct Rav1dPictureData {
    pub data: [Rav1dPictureDataComponent; 3],
}

#[derive(Clone, Default)]
pub struct Rav1dPicture {
    pub seq_hdr: Option<Arc<Rav1dSequenceHeader>>,
    pub frame_hdr: Option<Arc<Rav1dFrameHeader>>,
    pub data: Option<Arc<Rav1dPictureData>>,
    pub stride: [isize; 2],
    pub p: Rav1dPictureParameters,
}

impl std::fmt::Debug for Rav1dPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picture")
            .field("w", &self.p.w)
            .field("h", &self.p.h)
            .field("layout", &self.p.layout)
            .field("bpc", &self.p.bpc)
            .finish()
    }
}

impl Rav1dPicture {
    #[inline]
    pub fn width(&self) -> u32 {
        self.p.w as u32
    }

    #[inline]
    pub fn height(&self) -> u32 {
        self.p.h as u32
    }

    #[inline]
    pub fn bit_depth(&self) -> usize {
        self.p.bpc as usize
    }

    #[inline]
    pub fn pixel_layout(&self) -> Rav1dPixelLayout {
        self.p.layout
    }

    #[inline]
    pub fn matrix_coefficients(&self) -> u16 {
        self.seq_hdr.as_ref().map_or(2, |s| u16::from(s.mtrx.0))
    }

    #[inline]
    pub fn is_full_range(&self) -> bool {
        self.seq_hdr.as_ref().is_some_and(|s| s.color_range != 0)
    }

    #[inline]
    pub fn has_grain(&self) -> bool {
        self.frame_hdr.as_ref().is_some_and(|fh| {
            let d = &fh.film_grain.data;
            fh.film_grain.present != 0
                && (d.num_y_points != 0
                    || d.num_uv_points[0] != 0
                    || d.num_uv_points[1] != 0
                    || (d.clip_to_restricted_range && d.chroma_scaling_from_luma))
        })
    }

    #[inline]
    pub fn stride_of(&self, plane: usize) -> usize {
        self.stride[usize::from(plane != 0)] as usize
    }

    #[inline]
    pub fn plane(&self, plane: usize) -> SyncAllGuard<'_, Vec<u8>> {
        self.data.as_ref().unwrap().data[plane].borrow_all()
    }

    pub fn lf_offsets<BD: BitDepth>(&self, y: c_int) -> [Rav1dPictureDataComponentOffset<'_>; 3] {
        let layout = self.p.layout;
        let has_chroma = layout != Rav1dPixelLayout::I400;
        let data = &self.data.as_ref().unwrap().data;
        array::from_fn(|i| {
            let data = &data[has_chroma as usize * i];
            let ss_ver = layout == Rav1dPixelLayout::I420 && i != 0;
            data.with_offset::<BD>() + (y as isize * data.pixel_stride::<BD>() >> ss_ver as u8)
        })
    }
}

#[derive(Clone, Default)]
pub(crate) struct Rav1dThreadPicture {
    pub p: Rav1dPicture,
    pub visible: bool,
    pub showable: bool,
    pub flags: PictureFlags,
}

pub(crate) fn picture_alloc_with_edges(
    p: &mut Rav1dPicture,
    w: c_int,
    seq_hdr: Arc<Rav1dSequenceHeader>,
    frame_hdr: Arc<Rav1dFrameHeader>,
) -> Rav1dResult {
    let params = Rav1dPictureParameters {
        w,
        h: frame_hdr.size.height,
        layout: seq_hdr.layout,
        bpc: 8,
    };
    let (stride, [y_sz, uv_sz]) = params.compact_strides_and_lens(seq_hdr.sb128 != 0);
    let data = [
        Rav1dPictureDataComponent::new(vec![0u8; y_sz], stride[0]),
        Rav1dPictureDataComponent::new(vec![0u8; uv_sz], stride[1]),
        Rav1dPictureDataComponent::new(vec![0u8; uv_sz], stride[1]),
    ];
    p.p = params;
    p.stride = stride;
    p.seq_hdr = Some(seq_hdr);
    p.frame_hdr = Some(frame_hdr);
    p.data = Some(Arc::new(Rav1dPictureData { data }));
    Ok(())
}

pub(crate) fn rav1d_thread_picture_alloc(
    p: &mut Rav1dThreadPicture,
    w: c_int,
    seq_hdr: Arc<Rav1dSequenceHeader>,
    frame_hdr: Arc<Rav1dFrameHeader>,
) -> Rav1dResult {
    p.visible = frame_hdr.show_frame != 0;
    p.showable = frame_hdr.showable_frame != 0;
    picture_alloc_with_edges(&mut p.p, w, seq_hdr, frame_hdr)
}

pub(crate) fn rav1d_picture_alloc_copy(
    dst: &mut Rav1dPicture,
    w: c_int,
    src: &Rav1dPicture,
) -> Rav1dResult {
    picture_alloc_with_edges(
        dst,
        w,
        src.seq_hdr.as_ref().unwrap().clone(),
        src.frame_hdr.as_ref().unwrap().clone(),
    )
}
