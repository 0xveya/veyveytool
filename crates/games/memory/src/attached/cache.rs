//! Values derived from one attachment: scanned code sites, resolved statics.

use {
    crate::attached::generation,
    std::sync::{Mutex, MutexGuard, PoisonError},
};

/// A value tied to the attached process. It is dropped on the next access
/// after any attach or detach (see [`generation`]), so nothing resolved
/// against one game process is ever used against another, even one that
/// reuses the same pid.
pub struct PerAttachment<T> {
    cell: Mutex<Option<(u64, T)>>,
}

impl<T> Default for PerAttachment<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> PerAttachment<T> {
    pub const fn new() -> Self {
        Self {
            cell: Mutex::new(None),
        }
    }

    fn lock(&self) -> (MutexGuard<'_, Option<(u64, T)>>, u64) {
        let mut cell = self.cell.lock().unwrap_or_else(PoisonError::into_inner);
        let current = generation();
        if cell.as_ref().is_some_and(|(owner, _)| *owner != current) {
            *cell = None;
        }
        (cell, current)
    }

    /// The cached value, or `init`'s result cached for this attachment. The
    /// lock is not held while `init` runs, so a slow scan blocks no reader.
    /// If the attachment changes, fail the operation. Its caller may have
    /// already checked a game version or resolved other addresses.
    pub fn get_or_try_init<E>(&self, init: impl FnOnce() -> Result<T, E>) -> Result<T, E>
    where
        T: Clone,
        E: From<crate::sys::sys_error::SysError>,
    {
        let owner = {
            let (cell, owner) = self.lock();
            if let Some((_, value)) = cell.as_ref() {
                return Ok(value.clone());
            }
            owner
        };
        let value = init()?;
        if !self.insert_at(owner, value.clone()) {
            return Err(crate::sys::sys_error::SysError::NotAttached.into());
        }
        Ok(value)
    }

    /// Stores `value` resolved under attachment `owner`, unless the
    /// attachment has changed since. Returns whether it was stored.
    fn insert_at(&self, owner: u64, value: T) -> bool {
        let (mut cell, current) = self.lock();
        let stored = current == owner;
        if stored {
            // Tagged with `owner`, so even an attach right after this check
            // makes the next access drop it.
            *cell = Some((owner, value));
        }
        stored
    }

    /// Runs `f` on the value of attachment `owner` (from [`generation`]
    /// before resolving), or does nothing if the attachment changed since.
    pub fn with_at<R>(&self, owner: u64, f: impl FnOnce(&mut T) -> R) -> Option<R>
    where
        T: Default,
    {
        let (mut cell, current) = self.lock();
        if cell.is_none() && current == owner {
            *cell = Some((owner, T::default()));
        }
        match cell.as_mut() {
            Some((at, value)) if *at == owner => Some(f(value)),
            _ => None,
        }
    }

    /// Runs `f` on this attachment's value, starting from `T::default()`.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R
    where
        T: Default,
    {
        let (mut cell, current) = self.lock();
        let (_, value) = cell.get_or_insert_with(|| (current, T::default()));
        f(value)
    }

    /// Forgets the value now.
    pub fn clear(&self) {
        *self.cell.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::sys::sys_error::SysError,
        crate::{
            game_version::{DarkSouls3Version, GameVersion},
            testing::{FakeGame, reattach},
        },
    };

    #[test]
    fn caches_until_the_attachment_changes() {
        static CACHE: PerAttachment<u32> = PerAttachment::new();
        let game = FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2));
        game.run(|| {
            let mut calls = 0;
            let mut get = || {
                CACHE.get_or_try_init(|| {
                    calls += 1;
                    Ok::<_, SysError>(7)
                })
            };
            assert_eq!(get().unwrap(), 7);
            assert_eq!(get().unwrap(), 7);
            reattach();
            assert_eq!(get().unwrap(), 7);
            assert_eq!(calls, 2);
            assert_eq!(CACHE.with(|v| *v), 7);
        });
    }

    /// A value resolved for one attachment never lands in the next one.
    #[test]
    fn results_from_a_replaced_attachment_are_dropped() {
        static CACHE: PerAttachment<u32> = PerAttachment::new();
        static MAP: PerAttachment<Vec<u32>> = PerAttachment::new();
        let game = FakeGame::new(GameVersion::DarkSouls3(DarkSouls3Version::Version1_15_2));
        game.run(|| {
            let value = CACHE.get_or_try_init(|| {
                reattach();
                Ok::<_, SysError>(1)
            });
            assert!(matches!(value, Err(SysError::NotAttached)));
            assert_eq!(CACHE.get_or_try_init(|| Ok::<_, SysError>(2)).unwrap(), 2);

            let owner = generation();
            reattach();
            assert_eq!(MAP.with_at(owner, |map| map.push(1)), None);
            assert_eq!(MAP.with(|map| map.len()), 0);
        });
    }
}
