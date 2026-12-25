use {
    std::{
        fmt::Display,
        marker::PhantomData,
        ops::{Deref, DerefMut},
        sync::{Mutex, MutexGuard, PoisonError, TryLockError},
        thread::{self, ThreadId},
    },
    veyveytool_memory::sys::sys_error::{PointerType, SysError, SysResult},
};

pub struct ObjRef<T, P: PointerType, U: ObjUpdater<T>> {
    obj_ins: Mutex<(u64, Option<T>)>,
    /// The thread that has it, which would wait for itself if it asked again.
    holder: Mutex<Option<ThreadId>>,
    _phantomdata: PhantomData<(P, U)>,
}

pub struct ObjGuard<'a, T> {
    guard: MutexGuard<'a, (u64, Option<T>)>,
    holder: &'a Mutex<Option<ThreadId>>,
}

impl<T> Drop for ObjGuard<'_, T> {
    fn drop(&mut self) {
        *self.holder.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

impl<T> Deref for ObjGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.guard.1.as_ref().unwrap()
    }
}

impl<T> DerefMut for ObjGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.guard.1.as_mut().unwrap()
    }
}

impl<T, P: PointerType, U: ObjUpdater<T>> Default for ObjRef<T, P, U> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, P, U> ObjRef<T, P, U>
where
    P: PointerType,
    U: ObjUpdater<T>,
{
    pub fn new() -> Self {
        let s = Self {
            obj_ins: Mutex::new((0, None)),
            holder: Mutex::new(None),
            _phantomdata: PhantomData,
        };
        s.update();
        s
    }

    /// The object this attachment last found. An error if this thread already
    /// has it: waiting for it would never end.
    fn current(&self) -> SysResult<ObjGuard<'_, T>> {
        let me = Some(thread::current().id());
        let guard = match self.obj_ins.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => {
                if *self.holder.lock().unwrap_or_else(PoisonError::into_inner) == me {
                    return Err(SysError::InUse);
                }
                self.obj_ins.lock().unwrap_or_else(PoisonError::into_inner)
            }
        };
        *self.holder.lock().unwrap_or_else(PoisonError::into_inner) = me;
        let mut current = ObjGuard {
            guard,
            holder: &self.holder,
        };
        let owner = veyveytool_memory::attached::generation();
        if current.guard.0 != owner {
            *current.guard = (owner, None);
        }
        Ok(current)
    }

    pub fn clear(&self) {
        if let Ok(mut current) = self.current() {
            current.guard.1 = None;
        }
    }

    pub fn replace_at(&self, owner: u64, value: T) -> SysResult {
        let mut current = self.current()?;
        if current.guard.0 != owner {
            return Err(SysError::NotAttached);
        }
        current.guard.1 = Some(value);
        Ok(())
    }

    pub fn update(&self) {
        if let Ok(mut current) = self.current() {
            U::update(&mut current.guard.1);
        }
    }

    /// Look for it again if the last time failed.
    pub fn find_missing(&self) {
        if let Ok(mut current) = self.current()
            && current.guard.1.is_none()
        {
            U::update(&mut current.guard.1);
        }
    }

    pub fn obj(&self) -> SysResult<ObjGuard<'_, T>> {
        let current = self.current()?;
        if current.guard.1.is_none() {
            return Err(SysError::null_pointer(P::instance()));
        }
        Ok(current)
    }
}

pub trait ObjUpdater<T> {
    fn update(obj_ins: &mut Option<T>);
}

#[derive(Debug)]
pub struct PlayerPointerType;

impl PointerType for PlayerPointerType {
    fn instance() -> &'static dyn PointerType
    where
        Self: Sized,
    {
        &PlayerPointerType
    }
}

impl Display for PlayerPointerType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Player not loaded")
    }
}

#[derive(Debug)]
pub struct TargetPointerType;

impl PointerType for TargetPointerType {
    fn instance() -> &'static dyn PointerType
    where
        Self: Sized,
    {
        &TargetPointerType
    }
}

impl Display for TargetPointerType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Target not found")
    }
}

#[cfg(test)]
mod tests {
    use super::{ObjRef, ObjUpdater, PlayerPointerType};
    use std::sync::{Arc, mpsc};
    use veyveytool_memory::sys::sys_error::SysError;

    struct Seven;

    impl ObjUpdater<i32> for Seven {
        fn update(obj_ins: &mut Option<i32>) {
            *obj_ins = Some(7);
        }
    }

    type Sevens = ObjRef<i32, PlayerPointerType, Seven>;

    #[test]
    fn asking_again_while_holding_it_is_an_error() {
        let sevens = Sevens::new();
        let held = sevens.obj().unwrap();
        assert!(matches!(sevens.obj(), Err(SysError::InUse)));
        drop(held);
        assert_eq!(*sevens.obj().unwrap(), 7);
        assert_eq!(*sevens.obj().unwrap(), 7);
    }

    #[test]
    fn another_thread_waits_its_turn() {
        let sevens = Arc::new(Sevens::new());
        let mut held = sevens.obj().unwrap();
        let (started, start) = mpsc::channel();
        let other = std::thread::spawn({
            let sevens = sevens.clone();
            move || {
                started.send(()).unwrap();
                *sevens.obj().unwrap()
            }
        });
        start.recv().unwrap();
        *held = 8;
        drop(held);
        assert_eq!(other.join().unwrap(), 8);
    }
}
