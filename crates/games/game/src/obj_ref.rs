use {
    std::{
        fmt::Display,
        marker::PhantomData,
        ops::{Deref, DerefMut},
        sync::{Mutex, MutexGuard},
    },
    veyveytool_memory::sys::sys_error::{PointerType, SysError, SysResult},
};

pub struct ObjRef<T, P: PointerType, U: ObjUpdater<T>> {
    obj_ins: Mutex<(u64, Option<T>)>,
    _phantomdata: PhantomData<(P, U)>,
}

pub struct ObjGuard<'a, T> {
    guard: MutexGuard<'a, (u64, Option<T>)>,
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
            _phantomdata: PhantomData,
        };
        s.update();
        s
    }

    fn current(&self) -> MutexGuard<'_, (u64, Option<T>)> {
        let mut guard = self
            .obj_ins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let owner = veyveytool_memory::attached::generation();
        if guard.0 != owner {
            *guard = (owner, None);
        }
        guard
    }

    pub fn clear(&self) {
        self.current().1 = None;
    }

    pub fn replace_at(&self, owner: u64, value: T) -> SysResult {
        let mut current = self.current();
        if current.0 != owner {
            return Err(SysError::NotAttached);
        }
        current.1 = Some(value);
        Ok(())
    }

    pub fn update(&self) {
        U::update(&mut self.current().1);
    }

    /// Look for it again if the last time failed.
    pub fn find_missing(&self) {
        let mut current = self.current();
        if current.1.is_none() {
            U::update(&mut current.1);
        }
    }

    pub fn obj(&self) -> SysResult<ObjGuard<'_, T>> {
        let guard = self.current();
        if guard.1.is_none() {
            return Err(SysError::null_pointer(P::instance()));
        }

        Ok(ObjGuard { guard })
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
