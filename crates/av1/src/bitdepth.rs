//! 8-bit-only pixel/coefficient trait definitions.
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
use std::ffi::{c_int, c_uint};
use std::fmt::{self, Display, Formatter};
use std::ops::{Add, Div, Mul, Rem, Shr};

use super::align::{Align8, ArrayDefault};
use super::compat::intops::clip;

pub trait FromPrimitive<T> {
    fn from_prim(t: T) -> Self;
}

pub trait ToPrimitive<T> {
    fn to_prim(self) -> T;
}

pub trait AsPrimitive {
    fn as_<T>(self) -> T
    where
        Self: ToPrimitive<T>;
}

impl<T, U> ToPrimitive<U> for T
where
    U: FromPrimitive<T>,
{
    #[inline(always)]
    fn to_prim(self) -> U {
        FromPrimitive::from_prim(self)
    }
}

impl<U> AsPrimitive for U {
    #[inline(always)]
    fn as_<T>(self) -> T
    where
        Self: ToPrimitive<T>,
    {
        self.to_prim()
    }
}

macro_rules! impl_from_primitive {
    ($T:ty => $U:ty) => {
        impl FromPrimitive<$T> for $U {
            #[inline(always)]
            fn from_prim(t: $T) -> $U {
                t as $U
            }
        }
    };
    ($T:ty => {$($U:ty),*}) => {
        $(impl_from_primitive!($T => $U);)*
    };
    ($T:ty => {$($U:ty),*, ...}) => {
        $(impl_from_primitive!($T => $U);)*
        impl_from_primitive!($T => {u8, u16, u32, u64, u128, usize});
        impl_from_primitive!($T => {i8, i16, i32, i64, i128, isize});
        impl_from_primitive!($T => {f32, f64});
    };
}

impl_from_primitive!(u8 => {char, ...});
impl_from_primitive!(u16 => {, ...});
impl_from_primitive!(u32 => {, ...});
impl_from_primitive!(u64 => {, ...});
impl_from_primitive!(u128 => {, ...});
impl_from_primitive!(usize => {, ...});
impl_from_primitive!(i8 => {, ...});
impl_from_primitive!(i16 => {, ...});
impl_from_primitive!(i32 => {, ...});
impl_from_primitive!(i64 => {, ...});
impl_from_primitive!(i128 => {, ...});
impl_from_primitive!(isize => {, ...});
impl_from_primitive!(f32 => {, ...});
impl_from_primitive!(f64 => {, ...});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BPC {
    BPC8,
}

impl BPC {
    #[inline(always)]
    pub const fn from_bitdepth_max(_bitdepth_max: c_int) -> Self {
        Self::BPC8
    }

    #[inline(always)]
    pub const fn bitdepth(&self) -> u8 {
        8
    }

    #[inline(always)]
    pub fn pxstride<T>(&self, n: T) -> T
    where
        T: Copy + Eq + From<u8> + Div<Output = T> + Rem<Output = T>,
    {
        n
    }

    #[inline(always)]
    pub fn coef_stride<T>(&self, n: T) -> T
    where
        T: Copy + Eq + From<u8> + Div<Output = T> + Rem<Output = T>,
    {
        n / 2u8.into()
    }
}

pub trait BitDepth: Clone + Copy + 'static {
    const BPC: BPC;
    const BITDEPTH: u8 = Self::BPC.bitdepth();

    type Pixel: Copy
        + Ord
        + Add<Output = Self::Pixel>
        + Mul<Output = Self::Pixel>
        + Shr<u8, Output = Self::Pixel>
        + From<u8>
        + Into<u16>
        + Into<usize>
        + Into<i32>
        + TryFrom<i32>
        + FromPrimitive<u16>
        + FromPrimitive<c_int>
        + FromPrimitive<c_uint>
        + ToPrimitive<i16>
        + ToPrimitive<c_int>
        + ToPrimitive<c_uint>;

    type AlignPixelX8: Copy;

    type Coef: Copy
        + From<i16>
        + Into<i32>
        + FromPrimitive<i16>
        + FromPrimitive<u16>
        + FromPrimitive<c_int>
        + FromPrimitive<c_uint>
        + ToPrimitive<c_int>
        + ToPrimitive<c_uint>
        + Add<Output = Self::Coef>
        + Display;

    type Entry: Copy
        + Default
        + ArrayDefault
        + FromPrimitive<i16>
        + FromPrimitive<c_int>
        + ToPrimitive<c_int>;

    type BitDepthMax;

    fn new(bitdepth_max: Self::BitDepthMax) -> Self;

    fn from_c(bitdepth_max: c_int) -> Self;

    fn into_c(self) -> c_int {
        self.bitdepth_max().into()
    }

    #[inline(always)]
    fn pixel_copy(dest: &mut [Self::Pixel], src: &[Self::Pixel], n: usize) {
        dest[..n].copy_from_slice(&src[..n]);
    }

    #[inline(always)]
    fn pixel_set(dest: &mut [Self::Pixel], val: Self::Pixel, n: usize) {
        dest[..n].fill(val);
    }

    #[inline(always)]
    fn iclip_pixel<T>(&self, pixel: T) -> Self::Pixel
    where
        T: Copy + Ord + TryInto<Self::Pixel> + ToPrimitive<Self::Pixel>,
        Self::Pixel: Into<T>,
    {
        clip(pixel, 0.into(), self.bitdepth_max())
    }

    #[inline(always)]
    fn pxstride<T>(n: T) -> T
    where
        T: Copy + Eq + TryFrom<usize> + From<u8> + Div<Output = T> + Rem<Output = T>,
    {
        Self::BPC.pxstride(n)
    }

    fn bitdepth(&self) -> u8;

    fn bitdepth_max(&self) -> Self::Pixel;

    fn get_intermediate_bits(&self) -> u8;

    const PREP_BIAS: i16;

    #[inline(always)]
    fn sub_prep_bias(pixel: i32) -> i16 {
        (pixel - i32::from(Self::PREP_BIAS)) as i16
    }

    fn from_u8_ref(b: &u8) -> &Self::Pixel;
    fn from_u8_mut(b: &mut u8) -> &mut Self::Pixel;
    fn from_u8_slice(b: &[u8]) -> &[Self::Pixel];
    fn from_u8_slice_mut(b: &mut [u8]) -> &mut [Self::Pixel];
    fn to_u8_slice(p: &[Self::Pixel]) -> &[u8];
    fn to_u8_slice_mut(p: &mut [Self::Pixel]) -> &mut [u8];
    fn from_i16_slice_mut(c: &mut [i16]) -> &mut [Self::Coef];
    fn to_i16_coef_slice_mut(c: &mut [Self::Coef]) -> &mut [i16];
    fn from_i16_array_mut<const N: usize>(c: &mut [i16; N]) -> &mut [Self::Coef; N];
    fn from_u8_array_ref<const N: usize>(b: &[u8; N]) -> &[Self::Pixel; N];
    fn from_u8_array_mut<const N: usize>(b: &mut [u8; N]) -> &mut [Self::Pixel; N];
    fn from_pal_ref(b: &[[u8; 8]; 3]) -> &[[Self::Pixel; 8]; 3];
    fn from_pal_mut(b: &mut [[u8; 8]; 3]) -> &mut [[Self::Pixel; 8]; 3];
    fn from_al_pal_ref(b: &[[[[u8; 8]; 3]; 32]; 2]) -> &[[[[Self::Pixel; 8]; 3]; 32]; 2];
    fn from_al_pal_mut(b: &mut [[[[u8; 8]; 3]; 32]; 2]) -> &mut [[[[Self::Pixel; 8]; 3]; 32]; 2];
}

#[derive(Clone, Copy)]
pub struct BitDepth8;

impl BitDepth for BitDepth8 {
    const BPC: BPC = BPC::BPC8;

    type Pixel = u8;
    type AlignPixelX8 = Align8<[Self::Pixel; 0]>;
    type Coef = i16;
    type Entry = i8;
    type BitDepthMax = ();

    #[inline(always)]
    fn new((): ()) -> Self {
        Self
    }

    #[inline(always)]
    fn from_c(_bitdepth_max: c_int) -> Self {
        Self
    }

    #[inline(always)]
    fn bitdepth(&self) -> u8 {
        8
    }

    #[inline(always)]
    fn bitdepth_max(&self) -> u8 {
        255
    }

    #[inline(always)]
    fn get_intermediate_bits(&self) -> u8 {
        4
    }

    const PREP_BIAS: i16 = 0;

    #[inline(always)]
    fn from_u8_ref(b: &u8) -> &u8 {
        b
    }
    #[inline(always)]
    fn from_u8_mut(b: &mut u8) -> &mut u8 {
        b
    }
    #[inline(always)]
    fn from_u8_slice(b: &[u8]) -> &[u8] {
        b
    }
    #[inline(always)]
    fn from_u8_slice_mut(b: &mut [u8]) -> &mut [u8] {
        b
    }
    #[inline(always)]
    fn to_u8_slice(p: &[u8]) -> &[u8] {
        p
    }
    #[inline(always)]
    fn to_u8_slice_mut(p: &mut [u8]) -> &mut [u8] {
        p
    }
    #[inline(always)]
    fn from_i16_slice_mut(c: &mut [i16]) -> &mut [i16] {
        c
    }
    #[inline(always)]
    fn to_i16_coef_slice_mut(c: &mut [i16]) -> &mut [i16] {
        c
    }
    #[inline(always)]
    fn from_i16_array_mut<const N: usize>(c: &mut [i16; N]) -> &mut [i16; N] {
        c
    }
    #[inline(always)]
    fn from_u8_array_ref<const N: usize>(b: &[u8; N]) -> &[u8; N] {
        b
    }
    #[inline(always)]
    fn from_u8_array_mut<const N: usize>(b: &mut [u8; N]) -> &mut [u8; N] {
        b
    }
    #[inline(always)]
    fn from_pal_ref(b: &[[u8; 8]; 3]) -> &[[u8; 8]; 3] {
        b
    }
    #[inline(always)]
    fn from_pal_mut(b: &mut [[u8; 8]; 3]) -> &mut [[u8; 8]; 3] {
        b
    }
    #[inline(always)]
    fn from_al_pal_ref(b: &[[[[u8; 8]; 3]; 32]; 2]) -> &[[[[u8; 8]; 3]; 32]; 2] {
        b
    }
    #[inline(always)]
    fn from_al_pal_mut(b: &mut [[[[u8; 8]; 3]; 32]; 2]) -> &mut [[[[u8; 8]; 3]; 32]; 2] {
        b
    }
}

pub struct DisplayPixel8(pub u8);

impl Display for DisplayPixel8 {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{:02x}", self.0)
    }
}

pub type LeftPixelRow<Pixel> = [Pixel; 4];
pub type LeftPixelRow2px<Pixel> = [Pixel; 2];
