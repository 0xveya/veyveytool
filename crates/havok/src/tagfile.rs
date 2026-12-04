//! Binary Havok tagfiles (`TAG0`, SDK 2015+: Dark Souls Remastered, Elden
//! Ring) and type compendiums (`TCM0`). Objects are read reflectively: every
//! type carries its fields' names and offsets, so callers ask for fields by
//! name. Layout knowledge follows SoulsAssetPipeline's Havoc reader (GPL-3.0).
use anyhow::{Context, Result, bail, ensure};

#[derive(Clone, Debug, Default)]
pub struct Type {
    pub name: String,
    parent: Option<usize>,
    flags: u64,
    format: u64,
    sub: Option<usize>,
    size: u64,
    fields: Vec<Field>,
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

pub struct Tagfile<'a> {
    data: &'a [u8],
    types: Vec<Type>,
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

fn section(data: &[u8], at: usize) -> Result<Section> {
    ensure!(at + 8 <= data.len(), "truncated tagfile section at {at:#x}");
    let word = u32::from_be_bytes(data[at..at + 4].try_into()?);
    let len = (word & 0x3FFF_FFFF) as usize;
    ensure!(
        len >= 8 && at + len <= data.len(),
        "bad tagfile section length"
    );
    Ok(Section {
        tag: data[at + 4..at + 8].try_into()?,
        start: at + 8,
        end: at + len,
        leaf: word & 0xC000_0000 != 0,
    })
}

fn children(data: &[u8], parent: &Section) -> Result<Vec<Section>> {
    let mut out = Vec::new();
    let mut at = parent.start;
    while at < parent.end {
        let s = section(data, at)?;
        at = s.end;
        out.push(s);
    }
    Ok(out)
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn u8(&mut self) -> Result<u8> {
        let b = *self.data.get(self.pos).context("truncated type section")?;
        self.pos += 1;
        Ok(b)
    }

    fn packed(&mut self) -> Result<u64> {
        let first = self.u8()? as u64;
        if first & 0x80 == 0 {
            return Ok(first);
        }
        let more = |c: &mut Self, n: usize, v: u64| -> Result<u64> {
            let mut v = v;
            for _ in 0..n {
                v = (v << 8) | c.u8()? as u64;
            }
            Ok(v)
        };
        Ok(match first >> 3 {
            0x10..=0x17 => more(self, 1, first)? & 0x3FFF,
            0x18..=0x1B => more(self, 2, first)? & 0x1F_FFFF,
            0x1C => more(self, 3, first)? & 0x7FF_FFFF,
            0x1D => more(self, 4, first)? & 0x7FF_FFFF_FFFF,
            0x1E => more(self, 7, first)? & 0x7FF_FFFF_FFFF_FFFF,
            0x1F if first & 7 == 0 => more(self, 5, first)? & 0xFF_FFFF_FFFF,
            0x1F => more(self, 8, 0)?,
            _ => bail!("bad packed int {first:#x}"),
        })
    }

    fn cstr(&mut self, end: usize) -> Result<String> {
        let start = self.pos;
        while self.pos < end && self.data[self.pos] != 0 {
            self.pos += 1;
        }
        let s = String::from_utf8_lossy(&self.data[start..self.pos]).into_owned();
        self.pos += 1;
        Ok(s)
    }
}

fn read_types(data: &[u8], type_section: &Section) -> Result<Vec<Type>> {
    let mut types: Vec<Type> = Vec::new();
    let mut type_strings = Vec::new();
    let mut field_strings = Vec::new();
    for sub in children(data, type_section)? {
        let mut c = Cursor {
            data,
            pos: sub.start,
        };
        let index = |v: u64| -> Option<usize> { (v as usize).checked_sub(1) };
        match &sub.tag {
            b"TSTR" | b"TST1" => {
                while c.pos < sub.end {
                    type_strings.push(c.cstr(sub.end)?);
                }
            }
            b"FSTR" | b"FST1" => {
                while c.pos < sub.end {
                    field_strings.push(c.cstr(sub.end)?);
                }
            }
            b"TNAM" | b"TNA1" => {
                let count = c.packed()? as usize;
                types = vec![Type::default(); count];
                for ty in types.iter_mut() {
                    ty.name = type_strings
                        .get(c.packed()? as usize)
                        .cloned()
                        .unwrap_or_default();
                    let mut templates = c.packed()?;
                    if templates >= 0x40 {
                        templates &= 0x3F;
                    }
                    for _ in 0..templates {
                        let name = type_strings
                            .get(c.packed()? as usize)
                            .cloned()
                            .unwrap_or_default();
                        // `t…` parameters name a type, the rest are values.
                        let _ = name;
                        c.packed()?;
                    }
                }
            }
            b"TBOD" | b"TBDY" => {
                while c.pos < sub.end {
                    let Some(ti) = index(c.packed()?) else {
                        continue;
                    };
                    let parent = index(c.packed()?);
                    let flags = c.packed()?;
                    let mut ty = types.get(ti).cloned().context("type index")?;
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
                        let count = b & 0x3F;
                        for _ in 0..count {
                            let name = field_strings
                                .get(c.packed()? as usize)
                                .cloned()
                                .unwrap_or_default();
                            c.packed()?; // field flags
                            let offset = c.packed()? as usize;
                            let fty = index(c.packed()?);
                            ty.fields.push(Field {
                                name,
                                offset,
                                ty: fty,
                            });
                        }
                    }
                    if flags & HAS_INTERFACES != 0 {
                        let n = c.packed()?;
                        for _ in 0..n {
                            c.packed()?;
                            c.packed()?;
                        }
                    }
                    types[ti] = ty;
                }
            }
            _ => {}
        }
    }
    Ok(types)
}

/// Types of a `TCM0` compendium (Elden Ring keeps them out of each `.hkx`).
pub fn compendium_types(data: &[u8]) -> Result<Vec<Type>> {
    let root = section(data, 0)?;
    ensure!(&root.tag == b"TCM0", "not a Havok compendium");
    for s in children(data, &root)? {
        if &s.tag == b"TYPE" {
            return read_types(data, &s);
        }
    }
    bail!("compendium without types")
}

impl<'a> Tagfile<'a> {
    pub fn is(data: &[u8]) -> bool {
        data.len() > 8 && &data[4..8] == b"TAG0"
    }

    pub fn parse(data: &'a [u8], compendium: Option<&[u8]>) -> Result<Self> {
        let root = section(data, 0)?;
        ensure!(&root.tag == b"TAG0", "not a Havok tagfile");
        let mut types = match compendium {
            Some(c) => compendium_types(c)?,
            None => Vec::new(),
        };
        let mut data_start = 0;
        let mut item_section = None;
        let mut needs_compendium = false;
        for s in children(data, &root)? {
            match &s.tag {
                b"DATA" => data_start = s.start,
                b"TYPE" => types = read_types(data, &s)?,
                b"TCRF" => needs_compendium = true,
                b"INDX" if !s.leaf => {
                    for sub in children(data, &s)? {
                        if &sub.tag == b"ITEM" {
                            item_section = Some((sub.start, sub.end));
                        }
                    }
                }
                _ => {}
            }
        }
        ensure!(
            !(needs_compendium && types.is_empty()),
            "this tagfile needs its .compendium"
        );
        let (start, end) = item_section.context("tagfile without items")?;
        let mut items = Vec::new();
        let mut at = start;
        while at + 12 <= end {
            let word = u32::from_le_bytes(data[at..at + 4].try_into()?);
            let pos = u32::from_le_bytes(data[at + 4..at + 8].try_into()?) as usize;
            let count = u32::from_le_bytes(data[at + 8..at + 12].try_into()?) as usize;
            let ti = (word & 0xFF_FFFF) as usize;
            items.push(Item {
                ty: ti.checked_sub(1),
                pos: data_start + pos,
                count,
            });
            at += 12;
        }
        Ok(Self { data, types, items })
    }

    pub fn ty(&self, i: usize) -> &Type {
        &self.types[i]
    }

    fn parent(&self, t: usize) -> Option<usize> {
        self.types[t].parent.filter(|p| *p != t)
    }

    pub fn format(&self, t: usize) -> u64 {
        let mut t = t;
        for _ in 0..64 {
            if self.types[t].flags & HAS_FORMAT != 0 {
                return self.types[t].format;
            }
            match self.parent(t) {
                Some(p) => t = p,
                None => return 0,
            }
        }
        0
    }

    pub fn size(&self, t: usize) -> usize {
        let mut t = t;
        for _ in 0..64 {
            if self.types[t].flags & HAS_SIZE != 0 {
                return self.types[t].size as usize;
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
        let mut t = Some(t);
        for _ in 0..64 {
            match t {
                Some(i) if self.types[i].name == name => return true,
                Some(i) => t = self.parent(i),
                None => return false,
            }
        }
        false
    }

    pub fn field(&self, obj: Obj, name: &str) -> Option<(Option<usize>, usize)> {
        let mut t = Some(obj.ty);
        for _ in 0..64 {
            let i = t?;
            if let Some(f) = self.types[i].fields.iter().find(|f| f.name == name) {
                return Some((f.ty, obj.pos + f.offset));
            }
            t = self.parent(i);
        }
        None
    }

    pub fn bytes(&self, pos: usize, n: usize) -> Option<&'a [u8]> {
        self.data.get(pos..pos + n)
    }

    pub fn u32_at(&self, pos: usize) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(pos, 4)?.try_into().ok()?))
    }
    pub fn i16_at(&self, pos: usize) -> Option<i16> {
        Some(i16::from_le_bytes(self.bytes(pos, 2)?.try_into().ok()?))
    }
    pub fn f32_at(&self, pos: usize) -> Option<f32> {
        Some(f32::from_le_bytes(self.bytes(pos, 4)?.try_into().ok()?))
    }
    pub fn floats_at(&self, pos: usize, n: usize) -> Option<Vec<f32>> {
        (0..n).map(|i| self.f32_at(pos + i * 4)).collect()
    }

    pub fn u32(&self, obj: Obj, name: &str) -> Option<u32> {
        self.u32_at(self.field(obj, name)?.1)
    }
    pub fn f32(&self, obj: Obj, name: &str) -> Option<f32> {
        self.f32_at(self.field(obj, name)?.1)
    }
    /// A field's raw position (structs such as `hkVector4` read in place).
    pub fn at(&self, obj: Obj, name: &str) -> Option<usize> {
        Some(self.field(obj, name)?.1)
    }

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

    /// Elements of an array item as objects.
    pub fn elements(&self, item: Item) -> Vec<Obj> {
        let Some(ty) = item.ty else {
            return Vec::new();
        };
        let size = self.size(ty);
        (0..item.count)
            .map(|i| Obj {
                ty,
                pos: item.pos + i * size,
            })
            .collect()
    }

    pub fn ptr(&self, obj: Obj, name: &str) -> Option<Obj> {
        let item = self.array(obj, name)?;
        Some(Obj {
            ty: item.ty?,
            pos: item.pos,
        })
    }

    pub fn string(&self, obj: Obj, name: &str) -> Option<String> {
        let item = self.array(obj, name)?;
        let bytes = self.bytes(item.pos, item.count)?;
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
    }

    /// Objects whose type (or an ancestor) is `name`.
    pub fn objects(&self, name: &str) -> Vec<Obj> {
        let mut out = Vec::new();
        for item in &self.items {
            let Some(ty) = item.ty else { continue };
            if self.is_a(ty, name) {
                out.extend(self.elements(*item));
            }
        }
        out
    }
}
