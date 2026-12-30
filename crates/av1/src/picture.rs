//! Compact, safe, 8-bit-only AV1 picture storage (no 128x128 over-padding,
//! no `MemPool`, zero `unsafe`).
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
use std::array;
use std::cell::{Ref, RefCell, RefMut};
use std::ffi::c_int;
use std::sync::Arc;

use super::bitdepth::BitDepth;
use super::compat::bitflags;
use super::compat::strided::Strided;
use super::compat::with_offset::WithOffset;
use super::disjoint_mut::{DisjointMut, SliceBounds};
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
}

pub struct Rav1dPictureDataComponent {
    pub(crate) data: DisjointMut<Vec<u8>>,
    stride: isize,
}

impl Strided for Rav1dPictureDataComponent {
    #[inline(always)]
    fn stride(&self) -> isize {
        self.stride
    }
}

impl Rav1dPictureDataComponent {
    pub fn new(buf: Vec<u8>, stride: isize) -> Self {
        Self {
            data: DisjointMut::new(buf),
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
    pub fn borrow_all(&self) -> Ref<'_, [u8]> {
        self.data.borrow_all()
    }

    #[inline(always)]
    pub fn borrow_all_mut(&self) -> RefMut<'_, [u8]> {
        self.data.borrow_all_mut()
    }

    #[inline(always)]
    pub fn index<BD: BitDepth>(&self, index: usize) -> Ref<'_, BD::Pixel> {
        self.data.element_as::<BD>(index)
    }

    #[inline(always)]
    pub fn index_mut<BD: BitDepth>(&self, index: usize) -> RefMut<'_, BD::Pixel> {
        self.data.mut_element_as::<BD>(index)
    }

    #[inline(always)]
    pub fn slice<BD: BitDepth, I: SliceBounds<u8, Output = [u8]>>(
        &self,
        index: I,
    ) -> Ref<'_, [BD::Pixel]> {
        self.data.slice_as::<BD, I>(index)
    }

    #[inline(always)]
    pub fn slice_mut<BD: BitDepth, I: SliceBounds<u8, Output = [u8]>>(
        &self,
        index: I,
    ) -> RefMut<'_, [BD::Pixel]> {
        self.data.mut_slice_as::<BD, I>(index)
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
    pub fn borrow_all(&self) -> Ref<'a, [u8]> {
        match *self {
            Self::Pic(p) => p.data.borrow_all(),
            Self::Buf(b) => Ref::map(b.data.borrow(), |s| &**s),
        }
    }

    #[inline(always)]
    pub fn borrow_all_mut(&self) -> RefMut<'a, [u8]> {
        match *self {
            Self::Pic(p) => p.data.borrow_all_mut(),
            Self::Buf(b) => RefMut::map(b.data.borrow_mut(), |s| &mut **s),
        }
    }

    #[inline(always)]
    pub fn index<BD: BitDepth>(&self, index: usize) -> Ref<'a, BD::Pixel> {
        match *self {
            Self::Pic(p) => p.index::<BD>(index),
            Self::Buf(b) => Ref::map(b.data.borrow(), |s| BD::from_u8_ref(&s[index])),
        }
    }

    #[inline(always)]
    pub fn index_mut<BD: BitDepth>(&self, index: usize) -> RefMut<'a, BD::Pixel> {
        match *self {
            Self::Pic(p) => p.index_mut::<BD>(index),
            Self::Buf(b) => RefMut::map(b.data.borrow_mut(), |s| BD::from_u8_mut(&mut s[index])),
        }
    }

    #[inline(always)]
    pub fn slice<BD: BitDepth, I: SliceBounds<u8, Output = [u8]>>(
        &self,
        index: I,
    ) -> Ref<'a, [BD::Pixel]> {
        match *self {
            Self::Pic(p) => p.slice::<BD, I>(index),
            Self::Buf(b) => Ref::map(b.data.borrow(), |s| BD::from_u8_slice(index.index_slice(s))),
        }
    }

    #[inline(always)]
    pub fn slice_mut<BD: BitDepth, I: SliceBounds<u8, Output = [u8]>>(
        &self,
        index: I,
    ) -> RefMut<'a, [BD::Pixel]> {
        match *self {
            Self::Pic(p) => p.slice_mut::<BD, I>(index),
            Self::Buf(b) => RefMut::map(b.data.borrow_mut(), |s| {
                BD::from_u8_slice_mut(index.index_slice_mut(s))
            }),
        }
    }
}

pub type Rav1dPictureDataComponentOffset<'a> = WithOffset<PlaneRef<'a>>;

impl<'a> Rav1dPictureDataComponentOffset<'a> {
    #[inline(always)]
    pub fn index<BD: BitDepth>(&self) -> Ref<'a, BD::Pixel> {
        self.data.index::<BD>(self.offset)
    }

    #[inline(always)]
    pub fn index_mut<BD: BitDepth>(&self) -> RefMut<'a, BD::Pixel> {
        self.data.index_mut::<BD>(self.offset)
    }

    #[inline(always)]
    pub fn slice<BD: BitDepth>(&self, len: usize) -> Ref<'a, [BD::Pixel]> {
        self.data.slice::<BD, _>((self.offset.., ..len))
    }

    #[inline(always)]
    pub fn slice_mut<BD: BitDepth>(&self, len: usize) -> RefMut<'a, [BD::Pixel]> {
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
    pub fn plane(&self, plane: usize) -> Ref<'_, [u8]> {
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
