//! Zero-dependency helpers replacing rav1d's small utility crates (`bitflags`,
//! `to_method`, `strum::EnumCount`, `in_range`, `enum_map`, `cursor`,
//! `with_offset`, `strided`, `intops`, `const_fn`, `pic_or_buf`).
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).

pub trait To: Sized {
    #[inline(always)]
    fn to<T>(self) -> T
    where
        Self: Into<T>,
    {
        self.into()
    }
}

impl<T> To for T {}

pub trait CellExt<T: Copy> {
    fn get_update(&self, f: impl FnOnce(T) -> T) -> T;
}

impl<T: Copy> CellExt<T> for std::cell::Cell<T> {
    #[inline(always)]
    fn get_update(&self, f: impl FnOnce(T) -> T) -> T {
        let old = self.get();
        self.set(f(old));
        old
    }
}

pub trait EnumCount {
    const COUNT: usize;
}

pub trait OptionError<E> {
    fn err_or<T>(self, ok: T) -> Result<T, E>;
}

impl<E> OptionError<E> for Option<E> {
    #[inline(always)]
    fn err_or<T>(self, ok: T) -> Result<T, E> {
        match self {
            Some(e) => Err(e),
            None => Ok(ok),
        }
    }
}

#[inline(always)]
pub fn ctz(mask: u32) -> i32 {
    mask.trailing_zeros() as i32
}

#[inline(always)]
pub fn clz(mask: u32) -> i32 {
    mask.leading_zeros() as i32
}

#[inline(always)]
pub fn clzll(mask: u64) -> i32 {
    mask.leading_zeros() as i32
}

macro_rules! const_for {
    ($index:ident in $range:expr, step_by $step:expr => $block:block) => {{
        let range: std::ops::Range<_> = $range;
        let step = $step;
        let mut $index = range.start;
        while $index < range.end {
            $block
            $index += step;
        }
    }};
    ($index:ident in $range:expr => $block:block) => {
        const_for!($index in $range, step_by 1 => $block)
    };
}
pub(crate) use const_for;

macro_rules! const_min {
    ($a:expr, $b:expr) => {{
        let a = $a;
        let b = $b;
        if a < b { a } else { b }
    }};
}
pub(crate) use const_min;

/// Minimal zero-dependency replacement for the `bitflags!` macro.
macro_rules! bitflags {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident: $ty:ty {
            $(
                $(#[$fmeta:meta])*
                const $fname:ident = $fval:expr;
            )*
        }
    ) => {
        $(#[$meta])*
        $vis struct $name($ty);

        #[allow(dead_code)]
        impl $name {
            $(
                $(#[$fmeta])*
                pub const $fname: Self = Self($fval);
            )*

            #[inline(always)]
            pub const fn empty() -> Self {
                Self(0)
            }

            #[inline(always)]
            pub const fn all() -> Self {
                Self(0 $(| $fval)*)
            }

            #[inline(always)]
            pub const fn bits(self) -> $ty {
                self.0
            }

            #[inline(always)]
            pub const fn from_bits_truncate(bits: $ty) -> Self {
                Self(bits & Self::all().0)
            }

            #[inline(always)]
            pub const fn from_bits_retain(bits: $ty) -> Self {
                Self(bits)
            }

            #[inline(always)]
            pub const fn is_empty(self) -> bool {
                self.0 == 0
            }

            #[inline(always)]
            pub const fn contains(self, other: Self) -> bool {
                (self.0 & other.0) == other.0
            }

            #[inline(always)]
            pub const fn intersects(self, other: Self) -> bool {
                (self.0 & other.0) != 0
            }

            #[inline(always)]
            pub const fn union(self, other: Self) -> Self {
                Self(self.0 | other.0)
            }

            #[inline(always)]
            pub const fn intersection(self, other: Self) -> Self {
                Self(self.0 & other.0)
            }

            #[inline(always)]
            pub const fn difference(self, other: Self) -> Self {
                Self(self.0 & !other.0)
            }

            #[inline(always)]
            pub fn insert(&mut self, other: Self) {
                self.0 |= other.0;
            }

            #[inline(always)]
            pub fn remove(&mut self, other: Self) {
                self.0 &= !other.0;
            }

            #[inline(always)]
            pub fn set(&mut self, other: Self, value: bool) {
                if value {
                    self.insert(other);
                } else {
                    self.remove(other);
                }
            }
        }

        impl std::ops::BitOr for $name {
            type Output = Self;
            #[inline(always)]
            fn bitor(self, rhs: Self) -> Self {
                Self(self.0 | rhs.0)
            }
        }

        impl std::ops::BitOrAssign for $name {
            #[inline(always)]
            fn bitor_assign(&mut self, rhs: Self) {
                self.0 |= rhs.0;
            }
        }

        impl std::ops::BitAnd for $name {
            type Output = Self;
            #[inline(always)]
            fn bitand(self, rhs: Self) -> Self {
                Self(self.0 & rhs.0)
            }
        }

        impl std::ops::BitAndAssign for $name {
            #[inline(always)]
            fn bitand_assign(&mut self, rhs: Self) {
                self.0 &= rhs.0;
            }
        }

        impl std::ops::BitXor for $name {
            type Output = Self;
            #[inline(always)]
            fn bitxor(self, rhs: Self) -> Self {
                Self(self.0 ^ rhs.0)
            }
        }

        impl std::ops::Sub for $name {
            type Output = Self;
            #[inline(always)]
            fn sub(self, rhs: Self) -> Self {
                Self(self.0 & !rhs.0)
            }
        }

        impl std::ops::Not for $name {
            type Output = Self;
            #[inline(always)]
            fn not(self) -> Self {
                Self(!self.0 & Self::all().0)
            }
        }
    };
}
pub(crate) use bitflags;

pub mod intops {
    use super::{clz, clzll};
    use crate::bitdepth::{AsPrimitive, ToPrimitive};
    use std::ffi::{c_int, c_uint};

    #[inline(always)]
    pub fn clip<T, U>(v: T, min: U, max: U) -> U
    where
        T: Copy + Ord + TryInto<U> + ToPrimitive<U>,
        U: Copy + Ord + Into<T>,
    {
        debug_assert!(min <= max);
        if v < min.into() {
            min
        } else if v > max.into() {
            max
        } else {
            v.as_()
        }
    }

    #[inline(always)]
    pub fn clip_u8<T>(v: T) -> u8
    where
        T: Copy + Ord + From<u8> + TryInto<u8> + ToPrimitive<u8>,
    {
        clip(v, u8::MIN, u8::MAX)
    }

    #[inline(always)]
    pub fn iclip(v: c_int, min: c_int, max: c_int) -> c_int {
        clip(v, min, max)
    }

    #[inline(always)]
    pub fn apply_sign(v: c_int, s: c_int) -> c_int {
        if s < 0 { -v } else { v }
    }

    #[inline(always)]
    pub fn apply_sign64(v: c_int, s: i64) -> c_int {
        if s < 0 { -v } else { v }
    }

    #[inline(always)]
    pub fn ulog2(v: c_uint) -> c_int {
        31 - clz(v)
    }

    #[inline(always)]
    pub fn u64log2(v: u64) -> c_int {
        63 - clzll(v)
    }

    #[inline(always)]
    pub fn inv_recenter(r: c_uint, v: c_uint) -> c_uint {
        if v > r << 1 {
            v
        } else if v & 1 == 0 {
            (v >> 1).wrapping_add(r)
        } else {
            r.wrapping_sub(v.wrapping_add(1) >> 1)
        }
    }
}

pub mod enum_map {
    use std::marker::PhantomData;
    use std::ops::{Index, IndexMut};

    pub trait EnumKey<const N: usize>: Sized + Copy {
        const VALUES: [Self; N];

        fn as_usize(self) -> usize;
    }

    pub trait DefaultValue {
        const DEFAULT: Self;
    }

    impl<T> DefaultValue for Option<T> {
        const DEFAULT: Self = None;
    }

    pub struct EnumMap<K, V, const N: usize>
    where
        K: EnumKey<N>,
    {
        array: [V; N],
        _phantom: PhantomData<K>,
    }

    macro_rules! enum_map_ty {
        ($K:ty, $V:ty) => {
            $crate::compat::enum_map::EnumMap<$K, $V, { <$K as $crate::compat::EnumCount>::COUNT }>
        };
    }
    pub(crate) use enum_map_ty;

    impl<K, V, const N: usize> EnumMap<K, V, N>
    where
        K: EnumKey<N>,
    {
        pub const fn new(array: [V; N]) -> Self {
            Self {
                array,
                _phantom: PhantomData,
            }
        }
    }

    impl<K, V, const N: usize> Index<K> for EnumMap<K, V, N>
    where
        K: EnumKey<N>,
    {
        type Output = V;

        #[inline(always)]
        fn index(&self, index: K) -> &Self::Output {
            &self.array[index.as_usize()]
        }
    }

    impl<K, V, const N: usize> IndexMut<K> for EnumMap<K, V, N>
    where
        K: EnumKey<N>,
    {
        #[inline(always)]
        fn index_mut(&mut self, index: K) -> &mut Self::Output {
            &mut self.array[index.as_usize()]
        }
    }

    macro_rules! enum_map {
        ($K:ty => $V:ty; match key { $($t:tt)* }) => {{
            use $crate::compat::enum_map::{EnumKey, EnumMap};

            let mut a = [<$V>::DEFAULT; <$K>::VALUES.len()];
            let mut i = 0;
            while i < <$K>::VALUES.len() {
                let key = <$K>::VALUES[i];
                use $K::*;
                let value = match key { $($t)* };
                a[key as usize] = value;
                i += 1;
            }
            EnumMap::<$K, $V, { <$K>::VALUES.len() }>::new(a)
        }};
    }
    pub(crate) use enum_map;
}

pub mod in_range {
    use super::const_for;
    use super::enum_map::DefaultValue;
    use std::fmt::{self, Debug, Display, Formatter};

    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
    pub struct InRange<T, const MIN: u128, const MAX: u128>(T);

    impl<T, const MIN: u128, const MAX: u128> InRange<T, MIN, MAX>
    where
        T: TryFrom<u128, Error: Debug>,
    {
        pub fn min() -> Self {
            Self(MIN.try_into().unwrap())
        }

        pub fn max() -> Self {
            Self(MAX.try_into().unwrap())
        }
    }

    impl<T, const MIN: u128, const MAX: u128> InRange<T, MIN, MAX>
    where
        T: TryFrom<u128, Error: Debug> + PartialEq + Eq + PartialOrd + Ord,
    {
        fn in_bounds(&self) -> bool {
            *self >= Self::min() && *self <= Self::max()
        }

        pub fn new(value: T) -> Option<Self> {
            let this = Self(value);
            this.in_bounds().then_some(this)
        }

        #[inline(always)]
        pub fn get(self) -> T {
            self.0
        }
    }

    impl<T, const MIN: u128, const MAX: u128> Default for InRange<T, MIN, MAX>
    where
        T: TryFrom<u128, Error: Debug>,
    {
        fn default() -> Self {
            Self::min()
        }
    }

    impl<T, const MIN: u128, const MAX: u128> Display for InRange<T, MIN, MAX>
    where
        T: Display,
    {
        fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
            write!(f, "{}", self.0)
        }
    }

    macro_rules! impl_const_new {
        ($T:ty) => {
            impl<const MIN: u128, const MAX: u128> DefaultValue for InRange<$T, MIN, MAX> {
                const DEFAULT: Self = Self(0);
            }

            impl<const MIN: u128, const MAX: u128> InRange<$T, MIN, MAX> {
                #[allow(unused)]
                pub const fn const_new(value: $T) -> Self {
                    assert!(value as u128 >= MIN && value as u128 <= MAX);
                    Self(value)
                }

                #[allow(unused)]
                pub const fn new_array<const N: usize>(a: [$T; N]) -> [Self; N] {
                    let mut b = [DefaultValue::DEFAULT; N];
                    const_for!(i in 0..N => {
                        b[i] = Self::const_new(a[i]);
                    });
                    b
                }
            }

            impl<const N: usize, const MIN: u128, const MAX: u128> DefaultValue
                for [InRange<$T, MIN, MAX>; N]
            {
                const DEFAULT: Self = [DefaultValue::DEFAULT; N];
            }
        };
    }

    impl_const_new!(u8);
    impl_const_new!(u16);
    impl_const_new!(u32);
    impl_const_new!(u64);
    impl_const_new!(u128);
    impl_const_new!(i8);
    impl_const_new!(i16);
    impl_const_new!(i32);
    impl_const_new!(i64);
    impl_const_new!(i128);
}

pub mod cursor {
    use std::ops::{Add, AddAssign, Index, IndexMut, Sub, SubAssign};

    pub struct CursorMut<'a, T> {
        data: &'a mut [T],
        index: usize,
    }

    impl<'a, T> CursorMut<'a, T> {
        #[inline(always)]
        pub fn new(data: &'a mut [T]) -> Self {
            CursorMut { data, index: 0 }
        }

        #[inline(always)]
        pub fn as_slice(&self) -> &[T] {
            &self.data[self.index..]
        }

        #[inline(always)]
        pub fn as_mut_slice(&mut self) -> &mut [T] {
            &mut self.data[self.index..]
        }

        #[inline(always)]
        pub fn clone(&mut self) -> CursorMut<'_, T> {
            CursorMut {
                data: self.data,
                index: self.index,
            }
        }
    }

    impl<'a, T> From<&'a mut [T]> for CursorMut<'a, T> {
        fn from(value: &'a mut [T]) -> Self {
            CursorMut::new(value)
        }
    }

    impl<T> Add<usize> for CursorMut<'_, T> {
        type Output = Self;
        #[inline(always)]
        fn add(mut self, rhs: usize) -> Self {
            self += rhs;
            self
        }
    }

    impl<T> AddAssign<usize> for CursorMut<'_, T> {
        #[inline(always)]
        fn add_assign(&mut self, rhs: usize) {
            self.index += rhs;
        }
    }

    impl<T> Sub<usize> for CursorMut<'_, T> {
        type Output = Self;
        #[inline(always)]
        fn sub(mut self, rhs: usize) -> Self {
            self -= rhs;
            self
        }
    }

    impl<T> SubAssign<usize> for CursorMut<'_, T> {
        #[inline(always)]
        fn sub_assign(&mut self, rhs: usize) {
            self.index -= rhs;
        }
    }

    impl<T> Index<usize> for CursorMut<'_, T> {
        type Output = T;
        #[inline(always)]
        fn index(&self, index: usize) -> &T {
            &self.data[self.index + index]
        }
    }

    impl<T> IndexMut<usize> for CursorMut<'_, T> {
        #[inline(always)]
        fn index_mut(&mut self, index: usize) -> &mut T {
            &mut self.data[self.index + index]
        }
    }

    impl<T> Index<isize> for CursorMut<'_, T> {
        type Output = T;
        #[inline(always)]
        fn index(&self, index: isize) -> &T {
            &self.data[(self.index as isize + index) as usize]
        }
    }

    impl<T> IndexMut<isize> for CursorMut<'_, T> {
        #[inline(always)]
        fn index_mut(&mut self, index: isize) -> &mut T {
            &mut self.data[(self.index as isize + index) as usize]
        }
    }

    impl<T> Index<i32> for CursorMut<'_, T> {
        type Output = T;
        #[inline(always)]
        fn index(&self, index: i32) -> &T {
            &self[index as isize]
        }
    }

    impl<T> IndexMut<i32> for CursorMut<'_, T> {
        #[inline(always)]
        fn index_mut(&mut self, index: i32) -> &mut T {
            &mut self[index as isize]
        }
    }
}

pub mod strided {
    use crate::bitdepth::BitDepth;
    use std::ops::{Deref, DerefMut};

    pub trait Strided {
        fn stride(&self) -> isize;

        #[inline(always)]
        fn pixel_stride<BD: BitDepth>(&self) -> isize {
            BD::pxstride(self.stride())
        }
    }

    impl<S: Strided> Strided for &S {
        #[inline(always)]
        fn stride(&self) -> isize {
            (*self).stride()
        }
    }

    #[derive(Clone, Copy)]
    pub struct WithStride<T> {
        pub buf: T,
        pub stride: isize,
    }

    impl<T> Strided for WithStride<T> {
        #[inline(always)]
        fn stride(&self) -> isize {
            self.stride
        }
    }

    impl<T> Deref for WithStride<T> {
        type Target = T;
        #[inline(always)]
        fn deref(&self) -> &T {
            &self.buf
        }
    }

    impl<T> DerefMut for WithStride<T> {
        #[inline(always)]
        fn deref_mut(&mut self) -> &mut T {
            &mut self.buf
        }
    }
}

pub mod with_offset {
    use super::strided::Strided;
    use std::ops::{Add, AddAssign, Sub, SubAssign};

    #[derive(Clone, Copy)]
    pub struct WithOffset<T> {
        pub data: T,
        pub offset: usize,
    }

    impl<T> WithOffset<T> {
        #[inline(always)]
        pub fn map<U>(self, map: impl FnOnce(T) -> U) -> WithOffset<U> {
            WithOffset {
                data: map(self.data),
                offset: self.offset,
            }
        }

        #[inline(always)]
        pub fn as_ref(&self) -> WithOffset<&T> {
            WithOffset {
                data: &self.data,
                offset: self.offset,
            }
        }
    }

    impl<T> AddAssign<usize> for WithOffset<T> {
        #[inline(always)]
        fn add_assign(&mut self, rhs: usize) {
            self.offset += rhs;
        }
    }

    impl<T> SubAssign<usize> for WithOffset<T> {
        #[inline(always)]
        fn sub_assign(&mut self, rhs: usize) {
            self.offset -= rhs;
        }
    }

    impl<T> AddAssign<isize> for WithOffset<T> {
        #[inline(always)]
        fn add_assign(&mut self, rhs: isize) {
            self.offset = self.offset.wrapping_add_signed(rhs);
        }
    }

    impl<T> SubAssign<isize> for WithOffset<T> {
        #[inline(always)]
        fn sub_assign(&mut self, rhs: isize) {
            self.offset = self.offset.wrapping_add_signed(-rhs);
        }
    }

    impl<T> Add<usize> for WithOffset<T> {
        type Output = Self;
        #[inline(always)]
        fn add(mut self, rhs: usize) -> Self {
            self += rhs;
            self
        }
    }

    impl<T> Sub<usize> for WithOffset<T> {
        type Output = Self;
        #[inline(always)]
        fn sub(mut self, rhs: usize) -> Self {
            self -= rhs;
            self
        }
    }

    impl<T> Add<isize> for WithOffset<T> {
        type Output = Self;
        #[inline(always)]
        fn add(mut self, rhs: isize) -> Self {
            self += rhs;
            self
        }
    }

    impl<T> Sub<isize> for WithOffset<T> {
        type Output = Self;
        #[inline(always)]
        fn sub(mut self, rhs: isize) -> Self {
            self -= rhs;
            self
        }
    }

    impl<S: Strided> Strided for WithOffset<S> {
        #[inline(always)]
        fn stride(&self) -> isize {
            self.data.stride()
        }
    }
}

pub mod pic_or_buf {
    use super::strided::{Strided, WithStride};
    use super::with_offset::WithOffset;
    use crate::disjoint_mut::{AsSlice, DisjointMut};
    use crate::picture::PlaneRef;

    pub enum PicOrBuf<'a, T: AsSlice<Target = u8>> {
        Pic(PlaneRef<'a>),
        Buf(WithStride<&'a DisjointMut<T>>),
    }

    impl<T: AsSlice<Target = u8>> Clone for PicOrBuf<'_, T> {
        #[inline(always)]
        fn clone(&self) -> Self {
            *self
        }
    }

    impl<T: AsSlice<Target = u8>> Copy for PicOrBuf<'_, T> {}

    impl<T: AsSlice<Target = u8>> Strided for PicOrBuf<'_, T> {
        #[inline(always)]
        fn stride(&self) -> isize {
            match self {
                Self::Pic(pic) => pic.stride(),
                Self::Buf(buf) => buf.stride(),
            }
        }
    }

    impl<'a, T: AsSlice<Target = u8>> WithOffset<PicOrBuf<'a, T>> {
        #[inline(always)]
        pub fn pic(pic: WithOffset<PlaneRef<'a>>) -> Self {
            Self {
                data: PicOrBuf::Pic(pic.data),
                offset: pic.offset,
            }
        }

        #[inline(always)]
        pub fn buf(buf: WithOffset<WithStride<&'a DisjointMut<T>>>) -> Self {
            Self {
                data: PicOrBuf::Buf(buf.data),
                offset: buf.offset,
            }
        }
    }
}
