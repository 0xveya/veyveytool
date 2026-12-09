//! Binary Havok packfiles (`0x57E0E057`): Dark Souls PTDE (hk2010, 32-bit)
//! and Dark Souls III / Bloodborne (hk2014, 64-bit). Objects are found through
//! the data section's virtual fixups (object start -> class name) and pointers
//! through its local (same section) and global (other object) fixups. Class
//! layouts follow SoulsAssetPipeline (GPL-3.0).
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;

pub struct Packfile<'a> {
    /// Data section bytes.
    data: &'a [u8],
    pub pointer: usize,
    local: HashMap<usize, usize>,
    global: HashMap<usize, usize>,
    pub objects: Vec<(String, usize)>,
}

fn u32_at(d: &[u8], p: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(p..p + 4)?.try_into().ok()?))
}

impl<'a> Packfile<'a> {
    pub fn is(data: &[u8]) -> bool {
        data.len() > 0x40 && data[..4] == [0x57, 0xE0, 0xE0, 0x57]
    }

    pub fn parse(file: &'a [u8]) -> Result<Self> {
        ensure!(Self::is(file), "not a Havok packfile");
        ensure!(file[0x11] == 1, "big-endian packfiles are not supported");
        let version = u32_at(file, 0x0C).context("header")?;
        let pointer = file[0x10] as usize;
        let mut at = if version >= 0x0B {
            0x40 + i16::from_le_bytes([file[0x3E], file[0x3F]]) as usize
        } else {
            0x40
        };
        let header_len = if version >= 0x0B { 0x40 } else { 0x30 };
        let mut sections = Vec::with_capacity(3);
        for _ in 0..3 {
            ensure!(at + 0x30 <= file.len(), "truncated section header");
            let name_end = file[at..at + 19].iter().position(|b| *b == 0).unwrap_or(19);
            let name = String::from_utf8_lossy(&file[at..at + name_end]).into_owned();
            let f = |i: usize| u32_at(file, at + 20 + i * 4).unwrap_or(0) as usize;
            sections.push((name, f(0), f(1), f(2), f(3), f(4)));
            at += header_len;
        }
        let (_, cls_start, cls_len, ..) = sections[0];
        let classes = file
            .get(cls_start..cls_start + cls_len)
            .context("class section")?;
        let (_, start, local_off, global_off, virtual_off, exports_off) = sections[2];
        let section = file.get(start..).context("data section")?;
        let data = section.get(..local_off).context("data section")?;
        let mut local = HashMap::new();
        let mut p = local_off;
        while p + 8 <= global_off {
            let src = u32_at(section, p).unwrap_or(u32::MAX);
            if src != u32::MAX {
                local.insert(src as usize, u32_at(section, p + 4).unwrap_or(0) as usize);
            }
            p += 8;
        }
        let mut global = HashMap::new();
        let mut p = global_off;
        while p + 12 <= virtual_off {
            let src = u32_at(section, p).unwrap_or(u32::MAX);
            if src != u32::MAX && u32_at(section, p + 4) == Some(2) {
                global.insert(src as usize, u32_at(section, p + 8).unwrap_or(0) as usize);
            }
            p += 12;
        }
        let mut objects = Vec::new();
        let mut p = virtual_off;
        while p + 12 <= exports_off {
            let src = u32_at(section, p).unwrap_or(u32::MAX);
            if src != u32::MAX {
                let name_at = u32_at(section, p + 8).unwrap_or(0) as usize;
                let end = classes[name_at.min(classes.len())..]
                    .iter()
                    .position(|b| *b == 0)
                    .map(|e| name_at + e)
                    .unwrap_or(classes.len());
                let name = String::from_utf8_lossy(&classes[name_at.min(end)..end]).into_owned();
                objects.push((name, src as usize));
            }
            p += 12;
        }
        Ok(Self {
            data,
            pointer,
            local,
            global,
            objects,
        })
    }

    pub fn find(&self, class: &str) -> Option<usize> {
        self.objects
            .iter()
            .find(|(n, _)| n == class)
            .map(|(_, p)| *p)
    }

    pub fn u32(&self, p: usize) -> Option<u32> {
        u32_at(self.data, p)
    }
    pub fn i16(&self, p: usize) -> Option<i16> {
        Some(i16::from_le_bytes(
            self.data.get(p..p + 2)?.try_into().ok()?,
        ))
    }
    pub fn f32(&self, p: usize) -> Option<f32> {
        Some(f32::from_le_bytes(
            self.data.get(p..p + 4)?.try_into().ok()?,
        ))
    }
    pub fn floats(&self, p: usize, n: usize) -> Option<Vec<f32>> {
        (0..n).map(|i| self.f32(p + i * 4)).collect()
    }
    pub fn bytes(&self, p: usize, n: usize) -> Option<&'a [u8]> {
        self.data.get(p..p + n)
    }

    /// Size of an `hkArray` (pointer, size, capacity).
    pub fn array_len(&self) -> usize {
        self.pointer + 8
    }

    /// `(data start, count)` of the `hkArray` at `p`.
    pub fn array(&self, p: usize) -> Option<(usize, usize)> {
        let count = self.u32(p + self.pointer)? as usize;
        if count == 0 {
            return Some((0, 0));
        }
        Some((*self.local.get(&p)?, count))
    }

    /// Target of a pointer to another object.
    pub fn object_ptr(&self, p: usize) -> Option<usize> {
        self.global.get(&p).copied()
    }

    pub fn cstring(&self, p: usize) -> Option<String> {
        let at = *self.local.get(&p)?;
        let rest = self.data.get(at..)?;
        let end = rest.iter().position(|b| *b == 0)?;
        Some(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
}
