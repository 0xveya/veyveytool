//! Safe alignment wrappers and default-constructible array helpers.
//! Adapted from rav1d (BSD-2-Clause; see `LICENSE.rav1d`).
use std::ops::{Deref, DerefMut, Index, IndexMut};

macro_rules! def_align {
    ($name:ident, $align:literal) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
        #[repr(align($align))]
        pub struct $name<T>(pub T);

        impl<T> Deref for $name<T> {
            type Target = T;

            #[inline(always)]
            fn deref(&self) -> &Self::Target {
                &self.0
            }
        }

        impl<T> DerefMut for $name<T> {
            #[inline(always)]
            fn deref_mut(&mut self) -> &mut Self::Target {
                &mut self.0
            }
        }

        impl<T, I> Index<I> for $name<T>
        where
            T: Index<I>,
        {
            type Output = T::Output;

            #[inline(always)]
            fn index(&self, index: I) -> &Self::Output {
                &self.0[index]
            }
        }

        impl<T, I> IndexMut<I> for $name<T>
        where
            T: IndexMut<I>,
        {
            #[inline(always)]
            fn index_mut(&mut self, index: I) -> &mut Self::Output {
                &mut self.0[index]
            }
        }
    };
}

def_align!(Align4, 4);
def_align!(Align8, 8);
def_align!(Align16, 16);
def_align!(Align32, 32);
def_align!(Align64, 64);

pub trait ArrayDefault {
    fn default() -> Self;
}

impl<T: Default + Copy, const N: usize> ArrayDefault for [T; N] {
    #[inline]
    fn default() -> Self {
        [T::default(); N]
    }
}

impl ArrayDefault for u8 {
    fn default() -> Self {
        0
    }
}

impl ArrayDefault for i8 {
    fn default() -> Self {
        0
    }
}

impl ArrayDefault for i16 {
    fn default() -> Self {
        0
    }
}

impl ArrayDefault for u16 {
    fn default() -> Self {
        0
    }
}

impl ArrayDefault for i32 {
    fn default() -> Self {
        0
    }
}

impl ArrayDefault for u32 {
    fn default() -> Self {
        0
    }
}

impl<T: ArrayDefault> ArrayDefault for Align4<T> {
    fn default() -> Self {
        Self(T::default())
    }
}

impl<T: ArrayDefault> ArrayDefault for Align8<T> {
    fn default() -> Self {
        Self(T::default())
    }
}

impl<T: ArrayDefault> ArrayDefault for Align16<T> {
    fn default() -> Self {
        Self(T::default())
    }
}

impl<T: ArrayDefault> ArrayDefault for Align32<T> {
    fn default() -> Self {
        Self(T::default())
    }
}

impl<T: ArrayDefault> ArrayDefault for Align64<T> {
    fn default() -> Self {
        Self(T::default())
    }
}

/// Plain vector aliases replacing rav1d's unsafe `AlignedVec<T, C>` in
/// single-threaded safe Rust.
pub type AlignedVec2<T> = Vec<T>;
pub type AlignedVec64<T> = Vec<T>;
