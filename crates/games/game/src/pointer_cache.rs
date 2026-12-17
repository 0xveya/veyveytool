//! Resolved pointers, cached until the next load screen.
//!
//! Each game names the pointers it walks (`ResolvedPtr`, `ResolvedChrPtr`) as a
//! fieldless enum. A cache holds one slot per variant in a fixed array, so a
//! lookup is an index and a compare: no hashing, no allocation, and the whole
//! cache fits in three cache lines, including its owner and base.

use {
    std::fmt::Debug,
    veyveytool_memory::{address::Pointer, sys::sys_error::SysResult},
};

/// Most keys one cache can hold. The largest key enum today has 15 variants.
pub const MAX_KEYS: usize = 16;

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Slots([u64; MAX_KEYS]);

pub struct PointerCache<K> {
    slots: Slots,
    games: [Option<veyveytool_memory::game_version::Game>; MAX_KEYS],
    owner: u64,
    pub base: Option<Pointer>,
    _key: std::marker::PhantomData<K>,
}

impl<K: PointerKey> Default for PointerCache<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: PointerKey> PointerCache<K> {
    pub fn new() -> Self {
        const {
            assert!(
                K::COUNT <= MAX_KEYS,
                "pointer key enum has too many variants"
            )
        };
        Self {
            slots: Slots([0; MAX_KEYS]),
            games: [None; MAX_KEYS],
            owner: veyveytool_memory::attached::generation(),
            base: None,
            _key: std::marker::PhantomData,
        }
    }

    pub fn new_with_base(base: Pointer) -> Self {
        Self {
            base: Some(base),
            ..Self::new()
        }
    }

    /// The pointer for `key`, resolving and caching it on first use. A null
    /// result is not cached: during a load it has to be read again later.
    pub fn lookup(&mut self, key: K) -> SysResult<Pointer> {
        let owner = veyveytool_memory::attached::generation();
        if self.owner != owner {
            if self.base.is_some() {
                return Err(veyveytool_memory::sys::sys_error::SysError::NotAttached);
            }
            self.clear_pointers();
            self.owner = owner;
        }
        let slot = key.index();
        let Some(&cached) = self.slots.0.get(slot) else {
            return Err(
                veyveytool_memory::sys::sys_error::SysError::UnsupportedFeature {
                    feature: "pointer cache key",
                },
            );
        };
        if cached != 0 {
            return Ok(Pointer::new(cached, self.games[slot]));
        }
        let pointer = K::lookup(self, key, self.base)?;
        if owner != veyveytool_memory::attached::generation() {
            return Err(veyveytool_memory::sys::sys_error::SysError::NotAttached);
        }
        self.slots.0[slot] = pointer.address;
        self.games[slot] = pointer.game;
        Ok(pointer)
    }

    pub fn owner(&self) -> u64 {
        self.owner
    }

    pub fn clear_pointers(&mut self) {
        self.slots = Slots([0; MAX_KEYS]);
    }
}

/// A fieldless enum of pointers to resolve. Implement `lookup` and add
/// [`pointer_key_index!`](crate::pointer_key_index) for `COUNT` and `index`.
pub trait PointerKey: Debug + Copy + Sized {
    const COUNT: usize;
    fn index(self) -> usize;
    fn lookup(
        cache: &mut PointerCache<Self>,
        key: Self,
        base: Option<Pointer>,
    ) -> SysResult<Pointer>;
}

/// `COUNT` and `index` for a [`PointerKey`] enum that derives `strum::EnumCount`.
#[macro_export]
macro_rules! pointer_key_index {
    () => {
        const COUNT: usize = <Self as $crate::__strum::EnumCount>::COUNT;
        fn index(self) -> usize {
            self as usize
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, Copy, strum::EnumCount)]
    enum Key {
        Root,
        Child,
    }

    impl PointerKey for Key {
        crate::pointer_key_index!();
        fn lookup(
            cache: &mut PointerCache<Self>,
            key: Self,
            _: Option<Pointer>,
        ) -> SysResult<Pointer> {
            Ok(match key {
                Key::Root => Pointer::from(0x1000),
                Key::Child => cache.lookup(Key::Root)? + 0x10,
            })
        }
    }

    #[test]
    fn caches_resolved_pointers_by_index() {
        let mut cache = PointerCache::<Key>::new();
        assert_eq!(cache.lookup(Key::Child).unwrap().address, 0x1010);
        assert_eq!(cache.slots.0[Key::Root as usize], 0x1000);
        cache.clear_pointers();
        assert_eq!(cache.slots.0[Key::Child as usize], 0);
        assert_eq!(std::mem::align_of::<Slots>(), 64);
        assert_eq!(std::mem::size_of::<PointerCache<Key>>(), 3 * 64);
    }
}
