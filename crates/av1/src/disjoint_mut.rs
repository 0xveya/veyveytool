//! Safe single-threaded interior-mutable slice container replacing rav1d's
//! concurrent `DisjointMut`. Zero `unsafe` code.
use std::cell::{Ref, RefCell, RefMut};
use std::ops::{
    Bound, Deref, DerefMut, Range, RangeFrom, RangeFull, RangeInclusive, RangeTo, RangeToInclusive,
};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use super::align::{Align4, Align8, Align16, Align32, Align64};

pub trait SliceBounds<T> {
    type Output: ?Sized;
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a Self::Output;
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut Self::Output;
}

impl<T> SliceBounds<T> for usize {
    type Output = T;
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a T {
        &slice[self]
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut T {
        &mut slice[self]
    }
}

impl<T> SliceBounds<T> for Range<usize> {
    type Output = [T];
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a [T] {
        &slice[self]
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut [T] {
        &mut slice[self]
    }
}

impl<T> SliceBounds<T> for RangeFrom<usize> {
    type Output = [T];
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a [T] {
        &slice[self]
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut [T] {
        &mut slice[self]
    }
}

impl<T> SliceBounds<T> for RangeFull {
    type Output = [T];
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a [T] {
        slice
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut [T] {
        slice
    }
}

impl<T> SliceBounds<T> for RangeTo<usize> {
    type Output = [T];
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a [T] {
        &slice[self]
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut [T] {
        &mut slice[self]
    }
}

impl<T> SliceBounds<T> for RangeToInclusive<usize> {
    type Output = [T];
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a [T] {
        &slice[self]
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut [T] {
        &mut slice[self]
    }
}

impl<T> SliceBounds<T> for RangeInclusive<usize> {
    type Output = [T];
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a [T] {
        &slice[self]
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut [T] {
        &mut slice[self]
    }
}

impl<T> SliceBounds<T> for (Bound<usize>, Bound<usize>) {
    type Output = [T];
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a [T] {
        &slice[self]
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut [T] {
        &mut slice[self]
    }
}

impl<T> SliceBounds<T> for (RangeFrom<usize>, RangeTo<usize>) {
    type Output = [T];
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a [T] {
        &slice[self.0.start..self.0.start + self.1.end]
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut [T] {
        &mut slice[self.0.start..self.0.start + self.1.end]
    }
}

impl<T> SliceBounds<T> for (RangeFrom<usize>, RangeToInclusive<usize>) {
    type Output = [T];
    #[inline(always)]
    fn index_slice<'a>(self, slice: &'a [T]) -> &'a [T] {
        &slice[self.0.start..=self.0.start + self.1.end]
    }
    #[inline(always)]
    fn index_slice_mut<'a>(self, slice: &'a mut [T]) -> &'a mut [T] {
        &mut slice[self.0.start..=self.0.start + self.1.end]
    }
}

pub trait AsSlice {
    type Target;
    fn as_slice(&self) -> &[Self::Target];
    fn as_mut_slice(&mut self) -> &mut [Self::Target];
}

impl<T> AsSlice for Vec<T> {
    type Target = T;
    #[inline(always)]
    fn as_slice(&self) -> &[T] {
        Vec::as_slice(self)
    }
    #[inline(always)]
    fn as_mut_slice(&mut self) -> &mut [T] {
        Vec::as_mut_slice(self)
    }
}

impl<T> AsSlice for Box<[T]> {
    type Target = T;
    #[inline(always)]
    fn as_slice(&self) -> &[T] {
        self
    }
    #[inline(always)]
    fn as_mut_slice(&mut self) -> &mut [T] {
        self
    }
}

impl<T, const N: usize> AsSlice for [T; N] {
    type Target = T;
    #[inline(always)]
    fn as_slice(&self) -> &[T] {
        self
    }
    #[inline(always)]
    fn as_mut_slice(&mut self) -> &mut [T] {
        self
    }
}

impl<T> AsSlice for [T] {
    type Target = T;
    #[inline(always)]
    fn as_slice(&self) -> &[T] {
        self
    }
    #[inline(always)]
    fn as_mut_slice(&mut self) -> &mut [T] {
        self
    }
}

macro_rules! impl_as_slice_align {
    ($($A:ident),*) => {
        $(
            impl<T: AsSlice> AsSlice for $A<T> {
                type Target = T::Target;
                #[inline(always)]
                fn as_slice(&self) -> &[T::Target] {
                    self.0.as_slice()
                }
                #[inline(always)]
                fn as_mut_slice(&mut self) -> &mut [T::Target] {
                    self.0.as_mut_slice()
                }
            }
        )*
    };
}
impl_as_slice_align!(Align4, Align8, Align16, Align32, Align64);

#[derive(Default)]
pub struct DisjointMut<T: ?Sized>(RefCell<T>);

pub type DisjointImmutGuard<'a, V> = Ref<'a, V>;
pub type DisjointMutGuard<'a, V> = RefMut<'a, V>;

pub type DisjointMutSlice<T> = DisjointMut<Box<[T]>>;
pub type SyncDisjointSlice<T> = SyncDisjointMut<Box<[T]>>;

/// Thread-safe counterpart to [`DisjointMut`] backed by [`RwLock`], used for
/// `Arc`-shared picture planes and reference metadata inside `Stream`.
#[derive(Default)]
pub struct SyncDisjointMut<T: ?Sized>(RwLock<T>);

pub struct SyncAllGuard<'a, T: ?Sized + AsSlice>(RwLockReadGuard<'a, T>);
impl<T: ?Sized + AsSlice> Deref for SyncAllGuard<'_, T> {
    type Target = [T::Target];
    #[inline(always)]
    fn deref(&self) -> &[T::Target] {
        self.0.as_slice()
    }
}

pub struct SyncAllMutGuard<'a, T: ?Sized + AsSlice>(RwLockWriteGuard<'a, T>);
impl<T: ?Sized + AsSlice> Deref for SyncAllMutGuard<'_, T> {
    type Target = [T::Target];
    #[inline(always)]
    fn deref(&self) -> &[T::Target] {
        self.0.as_slice()
    }
}
impl<T: ?Sized + AsSlice> DerefMut for SyncAllMutGuard<'_, T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [T::Target] {
        self.0.as_mut_slice()
    }
}

pub struct SyncIndexGuard<'a, T: ?Sized + AsSlice, I: SliceBounds<T::Target>> {
    guard: RwLockReadGuard<'a, T>,
    bounds: I,
}
impl<T: ?Sized + AsSlice, I: SliceBounds<T::Target> + Clone> Deref for SyncIndexGuard<'_, T, I> {
    type Target = I::Output;
    #[inline(always)]
    fn deref(&self) -> &I::Output {
        self.bounds.clone().index_slice(self.guard.as_slice())
    }
}

pub struct SyncIndexMutGuard<'a, T: ?Sized + AsSlice, I: SliceBounds<T::Target>> {
    guard: RwLockWriteGuard<'a, T>,
    bounds: I,
}
impl<T: ?Sized + AsSlice, I: SliceBounds<T::Target> + Clone> Deref for SyncIndexMutGuard<'_, T, I> {
    type Target = I::Output;
    #[inline(always)]
    fn deref(&self) -> &I::Output {
        self.bounds.clone().index_slice(self.guard.as_slice())
    }
}
impl<T: ?Sized + AsSlice, I: SliceBounds<T::Target> + Clone> DerefMut
    for SyncIndexMutGuard<'_, T, I>
{
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut I::Output {
        self.bounds
            .clone()
            .index_slice_mut(self.guard.as_mut_slice())
    }
}

impl<T> SyncDisjointMut<T> {
    #[inline(always)]
    pub const fn new(value: T) -> Self {
        Self(RwLock::new(value))
    }
}

impl<T: ?Sized + AsSlice> SyncDisjointMut<T> {
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.0.read().unwrap().as_slice().len()
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline(always)]
    pub fn ref_eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }

    #[inline(always)]
    pub fn borrow_all(&self) -> SyncAllGuard<'_, T> {
        SyncAllGuard(self.0.read().unwrap())
    }

    #[inline(always)]
    pub fn borrow_all_mut(&self) -> SyncAllMutGuard<'_, T> {
        SyncAllMutGuard(
            self.0
                .try_write()
                .expect("SyncDisjointMut already borrowed"),
        )
    }

    #[inline(always)]
    pub fn index<'a, I>(&'a self, bounds: I) -> SyncIndexGuard<'a, T, I>
    where
        I: SliceBounds<T::Target> + Clone,
    {
        SyncIndexGuard {
            guard: self.0.read().unwrap(),
            bounds,
        }
    }

    #[inline(always)]
    pub fn index_mut<'a, I>(&'a self, bounds: I) -> SyncIndexMutGuard<'a, T, I>
    where
        I: SliceBounds<T::Target> + Clone,
    {
        SyncIndexMutGuard {
            guard: self
                .0
                .try_write()
                .expect("SyncDisjointMut already borrowed"),
            bounds,
        }
    }
}

pub struct DisjointMutArcSlice<T> {
    pub inner: Arc<SyncDisjointMut<Box<[T]>>>,
}

impl<T> Clone for DisjointMutArcSlice<T> {
    #[inline(always)]
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }
}

impl<T> Deref for DisjointMutArcSlice<T> {
    type Target = SyncDisjointMut<Box<[T]>>;
    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl<T> FromIterator<T> for DisjointMutArcSlice<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self {
            inner: Arc::new(SyncDisjointMut::new(iter.into_iter().collect::<Box<[T]>>())),
        }
    }
}

impl<T> DisjointMut<T> {
    #[inline(always)]
    pub const fn new(value: T) -> Self {
        Self(RefCell::new(value))
    }

    #[inline(always)]
    pub fn get_mut(&mut self) -> &mut T {
        self.0.get_mut()
    }
}

impl<T: ?Sized + AsSlice> DisjointMut<T> {
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.0.borrow().as_slice().len()
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline(always)]
    pub fn ref_eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }

    #[inline(always)]
    pub fn borrow_all(&self) -> Ref<'_, [T::Target]> {
        Ref::map(self.0.borrow(), |t| t.as_slice())
    }

    #[inline(always)]
    pub fn borrow_all_mut(&self) -> RefMut<'_, [T::Target]> {
        RefMut::map(self.0.borrow_mut(), |t| t.as_mut_slice())
    }

    #[inline(always)]
    pub fn index<'a, I>(&'a self, bounds: I) -> Ref<'a, I::Output>
    where
        I: SliceBounds<T::Target>,
    {
        Ref::map(self.0.borrow(), |t| bounds.index_slice(t.as_slice()))
    }

    #[inline(always)]
    pub fn index_mut<'a, I>(&'a self, bounds: I) -> RefMut<'a, I::Output>
    where
        I: SliceBounds<T::Target>,
    {
        RefMut::map(self.0.borrow_mut(), |t| {
            bounds.index_slice_mut(t.as_mut_slice())
        })
    }

    #[inline(always)]
    pub fn index_elem(&self, idx: usize) -> Ref<'_, T::Target> {
        Ref::map(self.0.borrow(), |t| &t.as_slice()[idx])
    }

    #[inline(always)]
    pub fn index_elem_mut(&self, idx: usize) -> RefMut<'_, T::Target> {
        RefMut::map(self.0.borrow_mut(), |t| &mut t.as_mut_slice()[idx])
    }
}

impl<T> DisjointMut<Vec<T>> {
    #[inline]
    pub fn resize(&mut self, new_len: usize, value: T)
    where
        T: Clone,
    {
        self.0.get_mut().resize(new_len, value);
    }

    #[inline]
    pub fn resize_with<F: FnMut() -> T>(&mut self, new_len: usize, f: F) {
        self.0.get_mut().resize_with(new_len, f);
    }

    #[inline]
    pub fn clear(&mut self) {
        self.0.get_mut().clear();
    }
}

impl<T> FromIterator<T> for DisjointMutSlice<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self::new(iter.into_iter().collect::<Box<[T]>>())
    }
}

impl<T> From<Box<[T]>> for DisjointMutSlice<T> {
    fn from(value: Box<[T]>) -> Self {
        Self::new(value)
    }
}

impl<T: ?Sized + AsSlice<Target = u8>> DisjointMut<T> {
    #[inline(always)]
    pub fn element_as<BD: super::bitdepth::BitDepth>(&self, index: usize) -> Ref<'_, BD::Pixel> {
        Ref::map(self.0.borrow(), |t| BD::from_u8_ref(&t.as_slice()[index]))
    }

    #[inline(always)]
    pub fn mut_element_as<BD: super::bitdepth::BitDepth>(
        &self,
        index: usize,
    ) -> RefMut<'_, BD::Pixel> {
        RefMut::map(self.0.borrow_mut(), |t| {
            BD::from_u8_mut(&mut t.as_mut_slice()[index])
        })
    }

    #[inline(always)]
    pub fn slice_as<BD: super::bitdepth::BitDepth, I: SliceBounds<u8, Output = [u8]>>(
        &self,
        bounds: I,
    ) -> Ref<'_, [BD::Pixel]> {
        Ref::map(self.0.borrow(), |t| {
            BD::from_u8_slice(bounds.index_slice(t.as_slice()))
        })
    }

    #[inline(always)]
    pub fn mut_slice_as<BD: super::bitdepth::BitDepth, I: SliceBounds<u8, Output = [u8]>>(
        &self,
        bounds: I,
    ) -> RefMut<'_, [BD::Pixel]> {
        RefMut::map(self.0.borrow_mut(), |t| {
            BD::from_u8_slice_mut(bounds.index_slice_mut(t.as_mut_slice()))
        })
    }
}

impl DisjointMut<Vec<i16>> {
    #[inline(always)]
    pub fn mut_slice_coef<BD: super::bitdepth::BitDepth, I: SliceBounds<i16, Output = [i16]>>(
        &self,
        bounds: I,
    ) -> RefMut<'_, [BD::Coef]> {
        RefMut::map(self.0.borrow_mut(), |t| {
            BD::from_i16_slice_mut(bounds.index_slice_mut(t.as_mut_slice()))
        })
    }
}
