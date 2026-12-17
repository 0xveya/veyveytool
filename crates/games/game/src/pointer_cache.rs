use {
    std::{collections::HashMap, fmt::Debug, hash::Hash},
    strum::IntoEnumIterator,
    veyveytool_memory::{address::Pointer, sys::sys_error::SysResult},
};

pub struct PointerCache<K> {
    pub map: HashMap<K, Pointer>,
    pub base: Option<Pointer>,
}

impl<K: PointerKey> Default for PointerCache<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K> PointerCache<K>
where
    K: PointerKey,
{
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
            base: None,
        }
    }

    pub fn new_with_base(base: Pointer) -> Self {
        Self {
            map: HashMap::new(),
            base: Some(base),
        }
    }

    pub fn lookup(&mut self, key: K) -> SysResult<Pointer> {
        if let Some(&pointer) = self.map.get(&key) {
            return Ok(pointer);
        }

        let pointer = K::lookup(self, key, self.base)?;
        // A null pointer during a load must be read again later.
        if pointer.address != 0 {
            self.map.insert(key, pointer);
        }

        Ok(pointer)
    }

    pub fn clear_pointers(&mut self) {
        self.map.clear();
    }
}

pub trait PointerKey: IntoEnumIterator + Debug + Eq + Hash + Copy {
    fn lookup(
        cache: &mut PointerCache<Self>,
        key: Self,
        base: Option<Pointer>,
    ) -> SysResult<Pointer>
    where
        Self: Sized;
}
