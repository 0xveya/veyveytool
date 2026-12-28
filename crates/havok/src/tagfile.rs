//! Binary Havok tagfiles (`TAG0`, SDK 2015+: Dark Souls Remastered, Elden
//! Ring) and type compendiums (`TCM0`). Objects are read reflectively: every
//! type carries its fields' names and offsets, so callers ask for fields by
//! name. Layout knowledge follows SoulsAssetPipeline's Havoc reader (GPL-3.0).
use crate::Transform;
use anyhow::{Context, Result, bail, ensure};
use glam::Vec4;
use std::borrow::Cow;
use veyveytool_arena::{ArenaVec, scratch_small};
use veyveytool_formats::budget::Budget;

/// What all types and fields with their names may take, as many can share one
/// name. The largest compendium has a small part of that.
const MAX_TYPES: usize = 64 << 20;

#[derive(Clone, Debug, Default)]
pub struct Type {
    pub name: String,
    parent: Option<usize>,
    flags: u64,
    format: u64,
    sub: Option<usize>,
    size: u64,
    fields_start: u32,
    fields_len: u16,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub offset: usize,
    pub ty: Option<usize>,
}

#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub ty: Option<usize>,
    pub pos: usize,
    pub count: usize,
}

/// An object: its type and absolute position in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Obj {
    pub ty: usize,
    pub pos: usize,
}

#[derive(Clone, Debug, Default)]
struct TypeTable {
    types: Vec<Type>,
    fields: Vec<Field>,
}

/// Parsed `TCM0` compendium types, reusable across all `.hkx` files that share
/// the same compendium without reparsing or cloning type metadata.
#[derive(Clone, Debug)]
pub struct Compendium {
    table: TypeTable,
}

impl Compendium {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let root = section(data, 0)?;
        ensure!(&root.tag == b"TCM0", "not a Havok compendium");
        for s in SectionIter::new(data, &root) {
            let s = s?;
            if &s.tag == b"TYPE" {
                return Ok(Self {
                    table: read_type_table(data, &s)?,
                });
            }
        }
        bail!("compendium without types")
    }
}

enum TypeStore<'a> {
    Owned(TypeTable),
    Borrowed(&'a TypeTable),
}

impl TypeStore<'_> {
    #[inline]
    fn table(&self) -> &TypeTable {
        match self {
            TypeStore::Owned(t) => t,
            TypeStore::Borrowed(t) => t,
        }
    }
}

pub struct Tagfile<'a> {
    data: &'a [u8],
    types: TypeStore<'a>,
    items: Vec<Item>,
}

const HAS_FORMAT: u64 = 1;
const HAS_SUBTYPE: u64 = 2;
const HAS_VERSION: u64 = 4;
const HAS_SIZE: u64 = 8;
const HAS_ABSTRACT: u64 = 16;
const HAS_FIELDS: u64 = 32;
const HAS_INTERFACES: u64 = 64;

struct Section {
    tag: [u8; 4],
    start: usize,
    end: usize,
    leaf: bool,
}

#[inline]
fn section(data: &[u8], at: usize) -> Result<Section> {
    ensure!(at + 8 <= data.len(), "truncated tagfile section at {at:#x}");
    let word = u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    let len = (word & 0x3FFF_FFFF) as usize;
    ensure!(
        len >= 8 && at + len <= data.len(),
        "bad tagfile section length"
    );
    Ok(Section {
        tag: [data[at + 4], data[at + 5], data[at + 6], data[at + 7]],
        start: at + 8,
        end: at + len,
        leaf: word & 0xC000_0000 != 0,
    })
}

struct SectionIter<'a> {
    data: &'a [u8],
    at: usize,
    end: usize,
}

impl<'a> SectionIter<'a> {
    #[inline]
    fn new(data: &'a [u8], parent: &Section) -> Self {
        Self {
            data,
            at: parent.start,
            end: parent.end,
        }
    }
}

impl Iterator for SectionIter<'_> {
    type Item = Result<Section>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.at >= self.end {
            return None;
        }
        match section(self.data, self.at) {
            Ok(s) => {
                self.at = s.end;
                Some(Ok(s))
            }
            Err(e) => {
                self.at = self.end;
                Some(Err(e))
            }
        }
    }
}

/// Fast top-level `TCRF` probe without scanning payload bytes.
pub(crate) fn has_tcrf_section(data: &[u8]) -> bool {
    if let Ok(root) = section(data, 0)
        && &root.tag == b"TAG0"
    {
        for s in SectionIter::new(data, &root) {
            match s {
                Ok(s) if &s.tag == b"TCRF" => return true,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        return false;
    }
    let limit = data.len().min(4096 + 3);
    memchr::memmem::find(&data[..limit], b"TCRF").is_some()
}

/// 32-entry `(extra_bytes, mask)` lookup table indexed by `first >> 3` for Havok packed ints.
/// Entry `0x1F` is handled separately because `first & 7 == 0` uses 5 extra bytes while
/// `first & 7 != 0` reads 8 trailing bytes directly.
const PACKED_TABLE: [(u8, u64); 32] = [
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    (0, 0x7F),
    // 0x10..=0x17: 1 extra byte
    (1, 0x3FFF),
    (1, 0x3FFF),
    (1, 0x3FFF),
    (1, 0x3FFF),
    (1, 0x3FFF),
    (1, 0x3FFF),
    (1, 0x3FFF),
    (1, 0x3FFF),
    // 0x18..=0x1B: 2 extra bytes
    (2, 0x1F_FFFF),
    (2, 0x1F_FFFF),
    (2, 0x1F_FFFF),
    (2, 0x1F_FFFF),
    // 0x1C: 3 extra bytes
    (3, 0x7FF_FFFF),
    // 0x1D: 4 extra bytes
    (4, 0x7FF_FFFF_FFFF),
    // 0x1E: 7 extra bytes
    (7, 0x7FF_FFFF_FFFF_FFFF),
    // 0x1F: special-cased (5 or 8 extra bytes)
    (5, 0xFF_FFFF_FFFF),
];

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    #[inline(always)]
    fn u8(&mut self) -> Result<u8> {
        let b = *self.data.get(self.pos).context("truncated type section")?;
        self.pos += 1;
        Ok(b)
    }

    #[inline(always)]
    fn packed(&mut self) -> Result<u64> {
        let start = self.pos;
        let first = *self.data.get(start).context("truncated type section")?;
        if first < 0x80 {
            self.pos = start + 1;
            return Ok(first as u64);
        }
        let prefix = (first >> 3) as usize;
        if prefix == 0x1F && (first & 7) != 0 {
            let end = start + 9;
            ensure!(end <= self.data.len(), "truncated type section");
            // SAFETY: `start + 1..start + 9` is in bounds.
            let raw = unsafe { *(self.data.as_ptr().add(start + 1) as *const [u8; 8]) };
            self.pos = end;
            return Ok(u64::from_be_bytes(raw));
        }
        let (extra, mask) = PACKED_TABLE[prefix];
        let total = 1 + extra as usize;
        let end = start + total;
        ensure!(end <= self.data.len(), "truncated type section");
        if start + 8 <= self.data.len() {
            // SAFETY: `start..start + 8` is in bounds.
            let raw = unsafe { *(self.data.as_ptr().add(start) as *const [u8; 8]) };
            let val = u64::from_be_bytes(raw) >> (64 - total * 8);
            self.pos = end;
            return Ok(val & mask);
        }
        let mut v = first as u64;
        for i in 1..total {
            v = (v << 8) | self.data[start + i] as u64;
        }
        self.pos = end;
        Ok(v & mask)
    }
}

fn scan_cstrs<'a>(slice: &'a [u8], out: &mut ArenaVec<'_, Cow<'a, str>>) {
    let mut start = 0usize;
    for end in memchr::memchr_iter(0, slice) {
        out.push(String::from_utf8_lossy(&slice[start..end]));
        start = end + 1;
    }
    if start < slice.len() {
        out.push(String::from_utf8_lossy(&slice[start..]));
    }
}

fn read_type_table(data: &[u8], type_section: &Section) -> Result<TypeTable> {
    scratch_small(|arena| {
        let budget = Budget::new(MAX_TYPES);
        let mut types: Vec<Type> = Vec::new();
        let mut fields: Vec<Field> = Vec::new();
        let mut type_strings: ArenaVec<Cow<'_, str>> = arena.vec();
        let mut field_strings: ArenaVec<Cow<'_, str>> = arena.vec();
        for sub in SectionIter::new(data, type_section) {
            let sub = sub?;
            let mut c = Cursor {
                data,
                pos: sub.start,
            };
            let index = |v: u64| -> Option<usize> { (v as usize).checked_sub(1) };
            match &sub.tag {
                b"TSTR" | b"TST1" => {
                    scan_cstrs(&data[sub.start..sub.end], &mut type_strings);
                }
                b"FSTR" | b"FST1" => {
                    scan_cstrs(&data[sub.start..sub.end], &mut field_strings);
                }
                b"TNAM" | b"TNA1" => {
                    let count = c.packed()? as usize;
                    let room = budget.left() / size_of::<Type>();
                    types = Vec::with_capacity(count.min(sub.end - sub.start).min(room));
                    for _ in 0..count {
                        let name_idx = c.packed()? as usize;
                        let name = type_strings.get(name_idx).map_or("", |name| name);
                        budget.take(size_of::<Type>() + name.len())?;
                        let name = name.to_owned();
                        let mut templates = c.packed()?;
                        if templates >= 0x40 {
                            templates &= 0x3F;
                        }
                        for _ in 0..templates {
                            c.packed()?;
                            c.packed()?;
                        }
                        types.push(Type {
                            name,
                            ..Type::default()
                        });
                    }
                }
                b"TBOD" | b"TBDY" => {
                    while c.pos < sub.end {
                        let Some(ti) = index(c.packed()?) else {
                            continue;
                        };
                        let parent = index(c.packed()?);
                        let flags = c.packed()?;
                        let ty = types.get_mut(ti).context("type index")?;
                        ty.parent = parent;
                        ty.flags = flags;
                        if flags & HAS_FORMAT != 0 {
                            ty.format = c.packed()?;
                        }
                        if flags & HAS_SUBTYPE != 0 {
                            ty.sub = index(c.packed()?);
                        }
                        if flags & HAS_VERSION != 0 {
                            c.packed()?;
                        }
                        if flags & HAS_SIZE != 0 {
                            ty.size = c.packed()?;
                            c.packed()?; // alignment
                        }
                        if flags & HAS_ABSTRACT != 0 {
                            c.packed()?;
                        }
                        if flags & HAS_FIELDS != 0 {
                            let mut b = c.u8()? as u64;
                            if b == 0xC3 {
                                b = c.u8()? as u64;
                                if b == 0 {
                                    b = c.packed()?;
                                }
                            }
                            let count = (b & 0x3F) as usize;
                            let f_start = fields.len();
                            fields.reserve(count);
                            for _ in 0..count {
                                let name_idx = c.packed()? as usize;
                                let name = field_strings.get(name_idx).map_or("", |name| name);
                                budget.take(size_of::<Field>() + name.len())?;
                                let name = name.to_owned();
                                c.packed()?; // field flags
                                let offset = c.packed()? as usize;
                                let fty = index(c.packed()?);
                                fields.push(Field {
                                    name,
                                    offset,
                                    ty: fty,
                                });
                            }
                            ty.fields_start = f_start as u32;
                            ty.fields_len = (fields.len() - f_start) as u16;
                        }
                        if flags & HAS_INTERFACES != 0 {
                            let n = c.packed()?;
                            for _ in 0..n {
                                c.packed()?;
                                c.packed()?;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let known = types.len();
        let known = |ty: &Option<usize>| ty.is_none_or(|ty| ty < known);
        ensure!(
            types
                .iter()
                .all(|ty| { known(&ty.parent) && known(&ty.sub) && ty.size <= u32::MAX as u64 }),
            "a type refers to one that isn't there"
        );
        ensure!(
            fields
                .iter()
                .all(|field| known(&field.ty) && field.offset <= u32::MAX as usize),
            "a field refers to a type that isn't there"
        );
        Ok(TypeTable { types, fields })
    })
}

impl<'a> Tagfile<'a> {
    pub fn is(data: &[u8]) -> bool {
        data.len() > 8 && &data[4..8] == b"TAG0"
    }

    pub fn parse(data: &'a [u8], compendium: Option<&[u8]>) -> Result<Self> {
        let owned_comp = match compendium {
            Some(c) => Some(Compendium::parse(c)?.table),
            None => None,
        };
        Self::parse_inner(
            data,
            match owned_comp {
                Some(t) => TypeStore::Owned(t),
                None => TypeStore::Owned(TypeTable::default()),
            },
        )
    }

    /// Parse a tagfile borrowing a pre-parsed [`Compendium`] without cloning or reparsing types.
    pub fn parse_with_compendium(
        data: &'a [u8],
        compendium: Option<&'a Compendium>,
    ) -> Result<Self> {
        let initial = match compendium {
            Some(c) => TypeStore::Borrowed(&c.table),
            None => TypeStore::Owned(TypeTable::default()),
        };
        Self::parse_inner(data, initial)
    }

    fn parse_inner(data: &'a [u8], mut types: TypeStore<'a>) -> Result<Self> {
        let root = section(data, 0)?;
        ensure!(&root.tag == b"TAG0", "not a Havok tagfile");
        let mut data_start = 0;
        let mut item_section = None;
        let mut needs_compendium = false;
        for s in SectionIter::new(data, &root) {
            let s = s?;
            match &s.tag {
                b"DATA" => data_start = s.start,
                b"TYPE" => types = TypeStore::Owned(read_type_table(data, &s)?),
                b"TCRF" => needs_compendium = true,
                b"INDX" if !s.leaf => {
                    for sub in SectionIter::new(data, &s) {
                        let sub = sub?;
                        if &sub.tag == b"ITEM" {
                            item_section = Some((sub.start, sub.end));
                        }
                    }
                }
                _ => {}
            }
        }
        ensure!(
            !(needs_compendium && types.table().types.is_empty()),
            "this tagfile needs its .compendium"
        );
        let (start, end) = item_section.context("tagfile without items")?;
        let chunks = data[start..end].as_chunks::<12>().0;
        let known = types.table().types.len();
        let mut items = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            let word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let pos = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
            let count = u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as usize;
            let ti = (word & 0xFF_FFFF) as usize;
            ensure!(ti <= known, "an item of a type that isn't there");
            items.push(Item {
                ty: ti.checked_sub(1),
                pos: data_start + pos,
                // Nothing is smaller than a byte.
                count: count.min(data.len()),
            });
        }
        Ok(Self { data, types, items })
    }

    #[inline]
    fn type_table(&self) -> &TypeTable {
        self.types.table()
    }

    #[inline]
    pub fn ty(&self, i: usize) -> &Type {
        &self.type_table().types[i]
    }

    #[inline]
    fn parent(&self, t: usize) -> Option<usize> {
        self.type_table().types[t].parent.filter(|p| *p != t)
    }

    #[inline]
    fn fields_of(&self, t: usize) -> &[Field] {
        let table = self.type_table();
        let ty = &table.types[t];
        let start = ty.fields_start as usize;
        &table.fields[start..start + ty.fields_len as usize]
    }

    pub fn size(&self, t: usize) -> usize {
        let types = &self.type_table().types;
        let mut t = t;
        for _ in 0..64 {
            if types[t].flags & HAS_SIZE != 0 {
                return types[t].size as usize;
            }
            match self.parent(t) {
                Some(p) => t = p,
                None => return 0,
            }
        }
        0
    }

    /// `name` is the type or one of its ancestors.
    pub fn is_a(&self, t: usize, name: &str) -> bool {
        let types = &self.type_table().types;
        let mut t = Some(t);
        for _ in 0..64 {
            match t {
                Some(i) if types[i].name == name => return true,
                Some(i) => t = self.parent(i),
                None => return false,
            }
        }
        false
    }

    /// Resolve a field's `(field_type, relative_offset)` on type `ty` once.
    pub fn field_offset(&self, ty: usize, name: &str) -> Option<(Option<usize>, usize)> {
        let mut t = Some(ty);
        for _ in 0..64 {
            let i = t?;
            if let Some(f) = self.fields_of(i).iter().find(|f| f.name == name) {
                return Some((f.ty, f.offset));
            }
            t = self.parent(i);
        }
        None
    }

    pub fn field(&self, obj: Obj, name: &str) -> Option<(Option<usize>, usize)> {
        let (fty, off) = self.field_offset(obj.ty, name)?;
        Some((fty, obj.pos + off))
    }

    #[inline]
    pub fn bytes(&self, pos: usize, n: usize) -> Option<&'a [u8]> {
        self.data.get(pos..pos.checked_add(n)?)
    }

    #[inline]
    pub fn u32_at(&self, pos: usize) -> Option<u32> {
        let b = self.bytes(pos, 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    #[inline]
    pub fn f32_at(&self, pos: usize) -> Option<f32> {
        let b = self.bytes(pos, 4)?;
        Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn transforms_at(&self, pos: usize, count: usize) -> Vec<Transform> {
        let Some(avail) = self.data.len().checked_sub(pos) else {
            return Vec::new();
        };
        let n = count.min(avail / 48);
        let raw = &self.data[pos..pos + n * 48];
        raw.as_chunks::<48>()
            .0
            .iter()
            .map(Transform::from_bytes_le)
            .collect()
    }

    pub fn vec4s_at(&self, pos: usize, count: usize) -> Vec<Vec4> {
        let Some(avail) = self.data.len().checked_sub(pos) else {
            return Vec::new();
        };
        let n = count.min(avail / 16);
        let raw = &self.data[pos..pos + n * 16];
        raw.as_chunks::<16>()
            .0
            .iter()
            .map(|b| {
                Vec4::new(
                    f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                    f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
                    f32::from_le_bytes([b[8], b[9], b[10], b[11]]),
                    f32::from_le_bytes([b[12], b[13], b[14], b[15]]),
                )
            })
            .collect()
    }

    pub fn i16s_at(&self, pos: usize, count: usize) -> Vec<i16> {
        let Some(avail) = self.data.len().checked_sub(pos) else {
            return Vec::new();
        };
        let n = count.min(avail / 2);
        let raw = &self.data[pos..pos + n * 2];
        raw.as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect()
    }

    pub fn u32s_at(&self, pos: usize, count: usize) -> Vec<u32> {
        let Some(avail) = self.data.len().checked_sub(pos) else {
            return Vec::new();
        };
        let n = count.min(avail / 4);
        let raw = &self.data[pos..pos + n * 4];
        raw.as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect()
    }

    pub fn u32(&self, obj: Obj, name: &str) -> Option<u32> {
        self.u32_at(self.field(obj, name)?.1)
    }
    pub fn f32(&self, obj: Obj, name: &str) -> Option<f32> {
        self.f32_at(self.field(obj, name)?.1)
    }
    pub fn i16(&self, obj: Obj, name: &str) -> Option<i16> {
        let bytes = self.bytes(self.field(obj, name)?.1, 2)?;
        Some(i16::from_le_bytes([bytes[0], bytes[1]]))
    }

    #[inline]
    fn item_ref(&self, pos: usize) -> Option<Item> {
        let i = self.u32_at(pos)? as usize;
        if i == 0 {
            return None;
        }
        self.items.get(i).copied()
    }

    /// An array (or string / pointer target) field: the item holding its elements.
    pub fn array(&self, obj: Obj, name: &str) -> Option<Item> {
        self.item_ref(self.field(obj, name)?.1)
    }

    /// How many elements of `size` bytes fit between `pos` and the end.
    pub fn room(&self, pos: usize, size: usize) -> usize {
        self.data
            .len()
            .saturating_sub(pos)
            .checked_div(size)
            .unwrap_or(0)
    }

    /// The elements of an array field.
    pub fn elements(&self, obj: Obj, name: &str) -> impl Iterator<Item = Obj> + use<'_, 'a> {
        let array = self.array(obj, name);
        let array = array.and_then(|item| Some((item, item.ty?, self.size(item.ty?))));
        array.into_iter().flat_map(|(item, ty, size)| {
            let count = item.count.min(self.room(item.pos, size));
            (0..count).map(move |nth| Obj {
                ty,
                pos: item.pos + nth * size,
            })
        })
    }

    /// What the elements of an array field point to.
    pub fn pointers(&self, obj: Obj, name: &str) -> impl Iterator<Item = Obj> + use<'_, 'a> {
        let pointers = self.elements(obj, name);
        pointers.filter_map(|pointer| {
            let item = self.item_ref(pointer.pos)?;
            Some(Obj {
                ty: item.ty?,
                pos: item.pos,
            })
        })
    }

    pub fn ptr(&self, obj: Obj, name: &str) -> Option<Obj> {
        let item = self.array(obj, name)?;
        Some(Obj {
            ty: item.ty?,
            pos: item.pos,
        })
    }

    /// Read a string field directly at its pre-resolved field position `pos`.
    #[inline]
    pub fn string_at(&self, pos: usize) -> Option<String> {
        let item = self.item_ref(pos)?;
        let bytes = self.bytes(item.pos, item.count)?;
        let end = memchr::memchr(0, bytes).unwrap_or(bytes.len());
        Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    pub fn string(&self, obj: Obj, name: &str) -> Option<String> {
        self.string_at(self.field(obj, name)?.1)
    }

    /// Every object of exactly this type.
    pub fn objects(&self, name: &str) -> impl Iterator<Item = Obj> {
        self.items.iter().filter_map(move |item| {
            let ty = item.ty.filter(|_| item.count > 0)?;
            (self.ty(ty).name == name).then_some(Obj { ty, pos: item.pos })
        })
    }

    /// First object whose type (or an ancestor) is `name`, without allocating.
    pub fn first_object(&self, name: &str) -> Option<Obj> {
        for item in &self.items {
            let Some(ty) = item.ty else { continue };
            if item.count > 0 && self.is_a(ty, name) {
                return Some(Obj { ty, pos: item.pos });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed_reference(data: &[u8]) -> Result<(u64, usize)> {
        let mut pos = 0usize;
        let mut next = || -> Result<u8> {
            let b = *data.get(pos).context("eof")?;
            pos += 1;
            Ok(b)
        };
        let first = next()? as u64;
        if first & 0x80 == 0 {
            return Ok((first, pos));
        }
        let mut more = |n: usize, mut v: u64| -> Result<u64> {
            for _ in 0..n {
                v = (v << 8) | next()? as u64;
            }
            Ok(v)
        };
        let val = match first >> 3 {
            0x10..=0x17 => more(1, first)? & 0x3FFF,
            0x18..=0x1B => more(2, first)? & 0x1F_FFFF,
            0x1C => more(3, first)? & 0x7FF_FFFF,
            0x1D => more(4, first)? & 0x7FF_FFFF_FFFF,
            0x1E => more(7, first)? & 0x7FF_FFFF_FFFF_FFFF,
            0x1F if first & 7 == 0 => more(5, first)? & 0xFF_FFFF_FFFF,
            0x1F => more(8, 0)?,
            _ => bail!("bad"),
        };
        Ok((val, pos))
    }

    fn write_section(tag: &[u8; 4], leaf: bool, content: &[u8]) -> Vec<u8> {
        let word = (content.len() as u32 + 8) | u32::from(leaf) << 30;
        [&word.to_be_bytes()[..], tag, content].concat()
    }

    /// A compendium of `types` types that all have the name `name`.
    fn compendium(name: &str, types: u16) -> Vec<u8> {
        let count = (types | 0x8000).to_be_bytes();
        let names = [&count[..], &vec![0; types as usize * 2]].concat();
        let table = [
            write_section(b"TST1", true, name.as_bytes()),
            write_section(b"TNA1", true, &names),
        ];
        write_section(
            b"TCM0",
            false,
            &write_section(b"TYPE", false, &table.concat()),
        )
    }

    #[test]
    fn types_that_share_a_name_have_a_limit() {
        let few = Compendium::parse(&compendium("hkaBone", 3)).unwrap();
        assert!(few.table.types.iter().all(|ty| ty.name == "hkaBone"));
        assert_eq!(few.table.types.len(), 3);
        let long = "x".repeat(100_000);
        let error = Compendium::parse(&compendium(&long, 10_000)).unwrap_err();
        assert!(error.to_string().contains("too often"), "{error:#}");
    }

    #[test]
    fn packed_fast_matches_reference_all_prefixes() {
        let payload = [0x12u8, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0, 0x11, 0x22];
        for first in 0..=255u8 {
            // Test both with full 8+ bytes remaining (fast path) and exact minimal length (tail path).
            let mut full = vec![first];
            full.extend_from_slice(&payload);
            let (ref_val, ref_len) = packed_reference(&full).unwrap();

            let mut c_full = Cursor {
                data: &full,
                pos: 0,
            };
            assert_eq!(c_full.packed().unwrap(), ref_val, "first={first:#x} full");
            assert_eq!(c_full.pos, ref_len, "first={first:#x} full len");

            let exact = &full[..ref_len];
            let mut c_exact = Cursor {
                data: exact,
                pos: 0,
            };
            assert_eq!(c_exact.packed().unwrap(), ref_val, "first={first:#x} exact");
            assert_eq!(c_exact.pos, ref_len, "first={first:#x} exact len");
        }
    }

    fn tagged(tag: &[u8; 4], leaf: bool, content: &[u8]) -> Vec<u8> {
        let length = (content.len() as u32 + 8) | u32::from(leaf) << 30;
        [&length.to_be_bytes()[..], tag, content].concat()
    }

    /// Two types, the second with a field, and an item of `item`.
    fn tagfile(parent: u8, field: u8, item: u32) -> Vec<u8> {
        let types = [
            tagged(b"TSTR", true, b"base\0thing\0"),
            tagged(b"FSTR", true, b"value\0"),
            tagged(b"TNAM", true, &[2, 0, 0, 1, 0]),
            // Type 2 has a size of 4, aligned to 4, and one field at 0.
            tagged(b"TBOD", true, &[2, parent, 40, 4, 4, 1, 0, 0, 0, field]),
        ]
        .concat();
        let index = [item, 0, 1].map(u32::to_le_bytes).concat();
        let parts = [
            tagged(b"DATA", true, &7u32.to_le_bytes()),
            tagged(b"TYPE", false, &types),
            tagged(b"INDX", false, &tagged(b"ITEM", true, &index)),
        ];
        tagged(b"TAG0", false, &parts.concat())
    }

    #[test]
    fn types_that_are_not_there_are_errors() {
        let data = tagfile(1, 1, 2);
        let file = Tagfile::parse(&data, None).unwrap();
        let thing = file.first_object("base").unwrap();
        assert_eq!(file.u32(thing, "value"), Some(7));
        for (parent, field, item) in [(3, 1, 2), (1, 3, 2), (1, 1, 3), (1, 1, 0xFF_FFFF)] {
            assert!(Tagfile::parse(&tagfile(parent, field, item), None).is_err());
        }
    }
}
