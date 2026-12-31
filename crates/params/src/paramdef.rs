//! FromSoftware PARAMDEF definitions (binary `.paramdef` files, Paramdex XML,
//! and built-in known combat/map table fields) with typed field read/write.
//!
//! Binary PARAMDEF layout follows SoulsFormats (GPL-3.0).
use anyhow::{Context, Result, bail, ensure};
use rustc_hash::FxHashMap;
use std::path::Path;
use veyveytool_formats::reader::{Reader, decode_utf16le, encode_shift_jis, shift_jis};
use veyveytool_formats::{bnd, dcx};

/// Storage type of a PARAM field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldType {
    S8,
    U8,
    S16,
    U16,
    S32,
    U32,
    F32,
    F64,
    /// Fixed-length Shift-JIS / ASCII string of `n` bytes.
    FixStr(usize),
    /// Fixed-length UTF-16LE string of `n` code units (`2 * n` bytes).
    FixStrW(usize),
    /// Opaque padding bytes of length `n`.
    Dummy8(usize),
}

impl FieldType {
    pub fn byte_size(self) -> usize {
        match self {
            Self::S8 | Self::U8 => 1,
            Self::S16 | Self::U16 => 2,
            Self::S32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
            Self::FixStr(n) | Self::Dummy8(n) => n,
            Self::FixStrW(n) => n * 2,
        }
    }

    fn bit_unit_bits(self) -> Option<u8> {
        match self {
            Self::U8 | Self::Dummy8(1) => Some(8),
            Self::U16 => Some(16),
            Self::U32 => Some(32),
            _ => None,
        }
    }
}

/// One field inside a [`ParamDef`], with resolved byte & bit offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldDef {
    pub name: String,
    pub ty: FieldType,
    pub bit_size: Option<u8>,
    pub byte_offset: usize,
    pub bit_offset: u8,
}

/// Decoded value of a single field.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Int(i64),
    Uint(u64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
}

/// Field layout of one PARAM type (complete or partial).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamDef {
    pub param_type: String,
    pub data_version: u16,
    pub fields: Vec<FieldDef>,
    /// Total row byte length when `complete` is `true`, or minimum expected row size.
    pub row_size: usize,
    /// `true` when `fields` cover every byte of the row (no `_raw` fallback needed).
    pub complete: bool,
}

impl ParamDef {
    /// Parse a FromSoftware binary `.paramdef` (v101–v106 and v201–v203, DCX or plain).
    pub fn parse_binary(data: &[u8]) -> Result<Self> {
        let raw = dcx::decompress_cow(data)?;
        ensure!(raw.len() >= 0x30, "PARAMDEF too short");
        let big_endian = raw[0x2C] != 0;
        let unicode = raw[0x2D] != 0;
        let format_version = u16::from_le_bytes([raw[0x2E], raw[0x2F]]);
        let r = if big_endian {
            Reader::big(&raw)
        } else {
            Reader::new(&raw)
        };
        let header_size = r.u16_at(0x04)? as usize;
        let data_version = r.u16_at(0x06)?;
        let field_count = r.u16_at(0x08)? as usize;
        let field_size = r.u16_at(0x0A)? as usize;
        let param_type = if format_version >= 202 {
            let off = r.u64_at(0x10)? as usize;
            shift_jis(r.cstr_bytes_at(off)?)
        } else {
            let slot = &raw[0x0C..0x2C];
            let end = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
            String::from_utf8_lossy(&slot[..end]).trim_end().to_owned()
        };

        let start = header_size.max(0x30);
        let field_count = r.table(start, field_count, field_size)?;
        let mut raw_fields = Vec::with_capacity(field_count);
        for i in 0..field_count {
            let at = start + i * field_size;
            let (ty_str, name_str, byte_count) =
                read_binary_field(&raw, &r, at, format_version, unicode)?;
            raw_fields.push((ty_str, name_str, byte_count));
        }

        let (fields, row_size) = layout_fields(&raw_fields)?;
        Ok(Self {
            param_type,
            data_version,
            fields,
            row_size,
            complete: true,
        })
    }

    /// Parse a Paramdex `.xml` file.
    pub fn parse_xml(xml: &str) -> Result<Self> {
        let doc = roxmltree::Document::parse(xml).context("parse PARAMDEF XML")?;
        let root = doc.root_element();
        let param_type = root
            .children()
            .find(|n| n.has_tag_name("ParamType"))
            .and_then(|n| n.text())
            .context("XML missing ParamType")?
            .trim()
            .to_owned();
        let data_version = root
            .children()
            .find(|n| n.has_tag_name("DataVersion"))
            .and_then(|n| n.text())
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(1);
        let fields_node = root
            .children()
            .find(|n| n.has_tag_name("Fields"))
            .context("XML missing Fields")?;
        let mut raw_fields = Vec::new();
        for node in fields_node.children().filter(|n| n.has_tag_name("Field")) {
            let def_attr = node.attribute("Def").context("XML Field missing Def")?;
            let (ty_str, name_str) = parse_xml_def_attr(def_attr)?;
            raw_fields.push((ty_str, name_str, None));
        }
        let (fields, row_size) = layout_fields(&raw_fields)?;
        Ok(Self {
            param_type,
            data_version,
            fields,
            row_size,
            complete: true,
        })
    }

    /// Read one field's value from `row` bytes.
    pub fn read_field(&self, row: &[u8], field: &FieldDef) -> Result<FieldValue> {
        let at = field.byte_offset;
        if let Some(bits) = field.bit_size {
            let unit_size = field.ty.byte_size();
            let slice = row
                .get(at..at + unit_size)
                .with_context(|| format!("field {} past end of row", field.name))?;
            let raw = match unit_size {
                1 => u64::from(slice[0]),
                2 => u64::from(u16::from_le_bytes([slice[0], slice[1]])),
                4 => u64::from(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])),
                _ => bail!("unsupported bitfield size {unit_size}"),
            };
            let mask = (1u64 << bits) - 1;
            return Ok(FieldValue::Uint((raw >> field.bit_offset) & mask));
        }
        let sz = field.ty.byte_size();
        let slice = row
            .get(at..at + sz)
            .with_context(|| format!("field {} past end of row", field.name))?;
        Ok(match field.ty {
            FieldType::S8 => FieldValue::Int(i64::from(slice[0] as i8)),
            FieldType::U8 => FieldValue::Uint(u64::from(slice[0])),
            FieldType::S16 => FieldValue::Int(i64::from(i16::from_le_bytes([slice[0], slice[1]]))),
            FieldType::U16 => FieldValue::Uint(u64::from(u16::from_le_bytes([slice[0], slice[1]]))),
            FieldType::S32 => FieldValue::Int(i64::from(i32::from_le_bytes([
                slice[0], slice[1], slice[2], slice[3],
            ]))),
            FieldType::U32 => FieldValue::Uint(u64::from(u32::from_le_bytes([
                slice[0], slice[1], slice[2], slice[3],
            ]))),
            FieldType::F32 => FieldValue::Float(f64::from(f32::from_le_bytes([
                slice[0], slice[1], slice[2], slice[3],
            ]))),
            FieldType::F64 => FieldValue::Float(f64::from_le_bytes(
                slice.try_into().expect("8 bytes for f64"),
            )),
            FieldType::FixStr(_) => {
                let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
                FieldValue::Str(shift_jis(&slice[..end]))
            }
            FieldType::FixStrW(_) => {
                let end = slice
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .position(|c| *c == [0, 0])
                    .map_or(slice.len(), |i| i * 2);
                FieldValue::Str(decode_utf16le(&slice[..end]))
            }
            FieldType::Dummy8(_) => FieldValue::Bytes(slice.to_vec()),
        })
    }

    /// Write one field's value into `row` bytes.
    pub fn write_field(&self, row: &mut [u8], field: &FieldDef, val: &FieldValue) -> Result<()> {
        let at = field.byte_offset;
        if let Some(bits) = field.bit_size {
            let unit_size = field.ty.byte_size();
            let slice = row
                .get_mut(at..at + unit_size)
                .with_context(|| format!("field {} past end of row", field.name))?;
            let v = match *val {
                FieldValue::Uint(u) => u,
                FieldValue::Int(i) if i >= 0 => i as u64,
                _ => bail!("expected unsigned integer for bitfield {}", field.name),
            };
            let mask = (1u64 << bits) - 1;
            let shifted_mask = mask << field.bit_offset;
            let mut cur = match unit_size {
                1 => u64::from(slice[0]),
                2 => u64::from(u16::from_le_bytes([slice[0], slice[1]])),
                4 => u64::from(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])),
                _ => bail!("unsupported bitfield size {unit_size}"),
            };
            cur = (cur & !shifted_mask) | ((v & mask) << field.bit_offset);
            match unit_size {
                1 => slice[0] = cur as u8,
                2 => slice.copy_from_slice(&(cur as u16).to_le_bytes()),
                4 => slice.copy_from_slice(&(cur as u32).to_le_bytes()),
                _ => unreachable!(),
            }
            return Ok(());
        }
        let sz = field.ty.byte_size();
        let slice = row
            .get_mut(at..at + sz)
            .with_context(|| format!("field {} past end of row", field.name))?;
        match (field.ty, val) {
            (FieldType::S8, FieldValue::Int(i)) => slice[0] = i8::try_from(*i)? as u8,
            (FieldType::U8, FieldValue::Uint(u)) => slice[0] = u8::try_from(*u)?,
            (FieldType::U8, FieldValue::Int(i)) => slice[0] = u8::try_from(*i)?,
            (FieldType::S16, FieldValue::Int(i)) => {
                slice.copy_from_slice(&i16::try_from(*i)?.to_le_bytes())
            }
            (FieldType::U16, FieldValue::Uint(u)) => {
                slice.copy_from_slice(&u16::try_from(*u)?.to_le_bytes())
            }
            (FieldType::U16, FieldValue::Int(i)) => {
                slice.copy_from_slice(&u16::try_from(*i)?.to_le_bytes())
            }
            (FieldType::S32, FieldValue::Int(i)) => {
                slice.copy_from_slice(&i32::try_from(*i)?.to_le_bytes())
            }
            (FieldType::U32, FieldValue::Uint(u)) => {
                slice.copy_from_slice(&u32::try_from(*u)?.to_le_bytes())
            }
            (FieldType::U32, FieldValue::Int(i)) => {
                slice.copy_from_slice(&u32::try_from(*i)?.to_le_bytes())
            }
            (FieldType::F32, FieldValue::Float(f)) => {
                slice.copy_from_slice(&(*f as f32).to_le_bytes())
            }
            (FieldType::F32, FieldValue::Int(i)) => {
                slice.copy_from_slice(&(*i as f32).to_le_bytes())
            }
            (FieldType::F64, FieldValue::Float(f)) => slice.copy_from_slice(&f.to_le_bytes()),
            (FieldType::F64, FieldValue::Int(i)) => {
                slice.copy_from_slice(&(*i as f64).to_le_bytes())
            }
            (FieldType::FixStr(n), FieldValue::Str(s)) => {
                slice.fill(0);
                let enc = encode_shift_jis(s);
                let len = enc.len().min(n);
                slice[..len].copy_from_slice(&enc[..len]);
            }
            (FieldType::FixStrW(n), FieldValue::Str(s)) => {
                slice.fill(0);
                for (i, u) in s.encode_utf16().take(n).enumerate() {
                    slice[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
                }
            }
            (FieldType::Dummy8(n), FieldValue::Bytes(b)) => {
                ensure!(
                    b.len() == n,
                    "dummy8 field {} expects {n} bytes, got {}",
                    field.name,
                    b.len()
                );
                slice.copy_from_slice(b);
            }
            _ => bail!("value type mismatch for field {}", field.name),
        }
        Ok(())
    }
}

fn read_cstr_fixed(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    shift_jis(&slice[..end])
}

fn read_binary_field(
    raw: &[u8],
    r: &Reader<'_>,
    at: usize,
    format_version: u16,
    unicode: bool,
) -> Result<(String, String, Option<usize>)> {
    if format_version >= 201 {
        // v201+: display name offset (u64) at +0x00, type[8] at +0x08, fmt[8] at +0x10,
        // def/min/max/inc (16 bytes), flags(4), byte_count(4), desc_off(8),
        // internal_type[32] at +0x38, internal_name[32] at +0x58.
        let ty = read_cstr_fixed(&raw[at + 0x08..at + 0x10]);
        let byte_count = r.i32_at(at + 0x28)? as usize;
        let internal_name = if format_version >= 202 {
            let off = r.u64_at(at + 0x58)? as usize;
            if unicode {
                r.utf16_at(off)?
            } else {
                r.sjis_at(off)?
            }
        } else {
            read_cstr_fixed(&raw[at + 0x58..at + 0x78])
        };
        Ok((ty, internal_name, Some(byte_count)))
    } else {
        // v101–v106 (DS1 / DSR / DS2): display_name[64] at +0x00, type[8] at +0x40,
        // fmt[8] at +0x48, def/min/max/inc (16 bytes) at +0x50, flags(4) at +0x60,
        // byte_count(4) at +0x64, desc_off(4/8), internal_type[32] at +0x6C,
        // internal_name[32] at +0x8C.
        let ty = read_cstr_fixed(&raw[at + 0x40..at + 0x48]);
        let byte_count = r.i32_at(at + 0x64)? as usize;
        let name_off = if format_version >= 106 { 0x90 } else { 0x8C };
        let internal_name = read_cstr_fixed(&raw[at + name_off..at + name_off + 32]);
        Ok((ty, internal_name, Some(byte_count)))
    }
}

fn parse_xml_def_attr(def: &str) -> Result<(String, String)> {
    let trimmed = def.trim();
    let (ty, rest) = trimmed
        .split_once(char::is_whitespace)
        .with_context(|| format!("bad XML Field Def {def:?}"))?;
    let name_part = rest.split('=').next().unwrap_or(rest).trim();
    Ok((ty.to_owned(), name_part.to_owned()))
}

fn layout_fields(raw_fields: &[(String, String, Option<usize>)]) -> Result<(Vec<FieldDef>, usize)> {
    let mut fields = Vec::with_capacity(raw_fields.len());
    let mut used_names: FxHashMap<String, usize> = FxHashMap::default();
    let mut offset = 0usize;
    let mut bit_state: Option<(u8, usize, u8)> = None; // (unit_bits, start_byte, bits_used)

    for (ty_str, raw_name, byte_count) in raw_fields {
        let (base_name, array_len, bit_size) = split_name_spec(raw_name);
        let ty = parse_field_type(ty_str, array_len, *byte_count)?;

        let unique_name = dedup_name(&mut used_names, &base_name);
        if let Some(bits) = bit_size {
            let unit_bits = ty
                .bit_unit_bits()
                .with_context(|| format!("bitfield on non-bitfield type {ty_str:?}"))?;
            let (byte_offset, bit_offset) = match bit_state {
                Some((prev_bits, prev_off, used))
                    if prev_bits == unit_bits && used.saturating_add(bits) <= unit_bits =>
                {
                    bit_state = Some((prev_bits, prev_off, used + bits));
                    (prev_off, used)
                }
                _ => {
                    let start = offset;
                    offset += ty.byte_size();
                    bit_state = Some((unit_bits, start, bits));
                    (start, 0)
                }
            };
            fields.push(FieldDef {
                name: unique_name,
                ty,
                bit_size: Some(bits),
                byte_offset,
                bit_offset,
            });
        } else {
            bit_state = None;
            let byte_offset = offset;
            offset += ty.byte_size();
            fields.push(FieldDef {
                name: unique_name,
                ty,
                bit_size: None,
                byte_offset,
                bit_offset: 0,
            });
        }
    }
    Ok((fields, offset))
}

fn split_name_spec(raw: &str) -> (String, Option<usize>, Option<u8>) {
    let trimmed = raw.trim();
    if let Some((name, rest)) = trimmed.split_once(':') {
        let bits = rest.trim().parse::<u8>().ok();
        return (name.trim().to_owned(), None, bits);
    }
    if let Some((name, rest)) = trimmed.split_once('[')
        && let Some(inner) = rest.strip_suffix(']')
    {
        let len = inner.trim().parse::<usize>().ok();
        return (name.trim().to_owned(), len, None);
    }
    (trimmed.to_owned(), None, None)
}

fn parse_field_type(
    ty_str: &str,
    array_len: Option<usize>,
    byte_count: Option<usize>,
) -> Result<FieldType> {
    Ok(match ty_str.trim() {
        "s8" => FieldType::S8,
        "u8" => FieldType::U8,
        "s16" => FieldType::S16,
        "u16" => FieldType::U16,
        "s32" | "b32" => FieldType::S32,
        "u32" => FieldType::U32,
        "f32" | "angle32" => FieldType::F32,
        "f64" => FieldType::F64,
        "fixstr" => FieldType::FixStr(array_len.or(byte_count).unwrap_or(1)),
        "fixstrW" => FieldType::FixStrW(array_len.or(byte_count.map(|b| b / 2)).unwrap_or(1)),
        "dummy8" => FieldType::Dummy8(array_len.or(byte_count).unwrap_or(1)),
        other => bail!("unsupported PARAMDEF field type {other:?}"),
    })
}

fn dedup_name(used: &mut FxHashMap<String, usize>, base: &str) -> String {
    let clean = if base.is_empty() { "field" } else { base };
    let count = used.entry(clean.to_owned()).or_insert(0);
    *count += 1;
    if *count == 1 {
        clean.to_owned()
    } else {
        format!("{clean}_{}", *count)
    }
}

/// Collection of [`ParamDef`]s keyed by uppercase `param_type`.
#[derive(Clone, Debug, Default)]
pub struct ParamDefSet {
    defs: FxHashMap<String, ParamDef>,
}

impl ParamDefSet {
    pub fn insert(&mut self, def: ParamDef) {
        self.defs.insert(def.param_type.to_ascii_uppercase(), def);
    }

    /// Look up a definition matching `param_type` and `row_size`.
    pub fn get(&self, param_type: &str, row_size: usize) -> Option<&ParamDef> {
        let def = self.defs.get(&param_type.to_ascii_uppercase())?;
        if def.complete {
            (def.row_size == row_size).then_some(def)
        } else {
            (row_size >= def.row_size).then_some(def)
        }
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// Load all `.paramdef` files from a `.paramdefbnd` / `.paramdefbnd.dcx` binder.
    pub fn load_paramdefbnd(&mut self, data: &[u8]) -> Result<usize> {
        let mut loaded = 0;
        bnd::with_entries(data, |entries| {
            for entry in entries {
                if !entry.ends_with_ascii_ci(b".paramdef") {
                    continue;
                }
                let bytes = entry.data_cow()?;
                if let Ok(def) = ParamDef::parse_binary(&bytes) {
                    self.insert(def);
                    loaded += 1;
                }
            }
            Ok(())
        })?;
        Ok(loaded)
    }

    /// Load definitions from a `.paramdef`, `.paramdefbnd[.dcx]`, `.xml`, or directory.
    pub fn load_path(&mut self, path: &Path) -> Result<usize> {
        if path.is_dir() {
            let mut total = 0;
            for entry in std::fs::read_dir(path)? {
                let p = entry?.path();
                if p.is_file() {
                    total += self.load_file(&p).unwrap_or(0);
                }
            }
            return Ok(total);
        }
        self.load_file(path)
    }

    fn load_file(&mut self, path: &Path) -> Result<usize> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if name.ends_with(".xml") {
            let xml = std::fs::read_to_string(path)?;
            self.insert(ParamDef::parse_xml(&xml)?);
            return Ok(1);
        }
        let data = std::fs::read(path)?;
        if name.contains(".paramdefbnd") {
            return self.load_paramdefbnd(&data);
        }
        if name.ends_with(".paramdef") || name.ends_with(".paramdef.dcx") {
            self.insert(ParamDef::parse_binary(&data)?);
            return Ok(1);
        }
        Ok(0)
    }

    /// Built-in partial definitions for the tables veyveytool already understands
    /// (used when no complete `.paramdef` / Paramdex XML is available).
    pub fn builtin(layout: crate::Layout) -> Self {
        let mut set = Self::default();
        let start = if layout == crate::Layout::Er { 4 } else { 0 };
        set.insert(partial_def(
            "BEHAVIOR_PARAM_ST",
            16,
            &[
                ("variationId", FieldType::S32, 0x00),
                ("behaviorJudgeId", FieldType::S32, 0x04),
                ("ezStateBehaviorType_old", FieldType::U8, 0x08),
                ("refType", FieldType::U8, 0x09),
                ("refId", FieldType::S32, 0x0C),
            ],
        ));
        set.insert(partial_def(
            "ATK_PARAM_ST",
            if layout == crate::Layout::Er {
                456
            } else {
                0x76
            },
            &[
                ("hit0_Radius", FieldType::F32, 0x00),
                ("hit1_Radius", FieldType::F32, 0x04),
                ("hit2_Radius", FieldType::F32, 0x08),
                ("hit3_Radius", FieldType::F32, 0x0C),
                ("knockbackDist", FieldType::F32, 0x10),
                ("hit0_DmyPoly1", FieldType::S16, 0x2C),
                ("hit1_DmyPoly1", FieldType::S16, 0x2E),
                ("hit2_DmyPoly1", FieldType::S16, 0x30),
                ("hit3_DmyPoly1", FieldType::S16, 0x32),
                ("hit0_DmyPoly2", FieldType::S16, 0x34),
                ("hit1_DmyPoly2", FieldType::S16, 0x36),
                ("hit2_DmyPoly2", FieldType::S16, 0x38),
                ("hit3_DmyPoly2", FieldType::S16, 0x3A),
                ("atkPhys", FieldType::S16, 0x50),
                ("atkMag", FieldType::S16, 0x52),
                ("atkFire", FieldType::S16, 0x54),
                ("atkThun", FieldType::S16, 0x56),
                ("throwTypeId", FieldType::S16, 0x68),
                ("damageLevel", FieldType::U8, 0x72),
                ("atkAttribute", FieldType::U8, 0x75),
            ],
        ));
        set.insert(partial_def(
            "NPC_PARAM_ST",
            start + 0x148,
            &[
                ("behaviorVariationId", FieldType::S32, start),
                ("turnVellocity", FieldType::F32, start + 0x10),
                ("hitRadius", FieldType::F32, start + 0x14),
            ],
        ));
        set.insert(partial_def(
            "NPC_THINK_PARAM_ST",
            start + 8,
            &[
                ("logicId", FieldType::S32, start),
                ("battleGoalID", FieldType::S32, start + 4),
            ],
        ));
        if layout == crate::Layout::Er {
            set.insert(partial_def(
                "BULLET_PARAM_ST",
                0x110,
                &[
                    ("atkId_Bullet", FieldType::S32, 0x00),
                    ("sfxId_Bullet", FieldType::S32, 0x04),
                    ("life", FieldType::F32, 0x10),
                    ("dist", FieldType::F32, 0x14),
                    ("gravityInRange", FieldType::F32, 0x1C),
                    ("gravityOutRange", FieldType::F32, 0x20),
                    ("initVellocity", FieldType::F32, 0x28),
                    ("accelInRange", FieldType::F32, 0x2C),
                    ("accelOutRange", FieldType::F32, 0x30),
                    ("maxVellocity", FieldType::F32, 0x34),
                    ("minVellocity", FieldType::F32, 0x38),
                    ("accelTime", FieldType::F32, 0x3C),
                    ("hitRadius", FieldType::F32, 0x44),
                    ("hitRadiusMax", FieldType::F32, 0x48),
                    ("spreadTime", FieldType::F32, 0x4C),
                    ("HitBulletID", FieldType::S32, 0x68),
                    ("numShoot", FieldType::S16, 0x80),
                    ("shootAngle", FieldType::S16, 0x84),
                    ("shootAngleInterval", FieldType::S16, 0x86),
                    ("shootAngleXInterval", FieldType::S16, 0x88),
                    ("intervalCreateBulletId", FieldType::S32, 0xAC),
                ],
            ));
        }
        set
    }
}

fn partial_def(param_type: &str, row_size: usize, fields: &[(&str, FieldType, usize)]) -> ParamDef {
    ParamDef {
        param_type: param_type.to_owned(),
        data_version: 0,
        fields: fields
            .iter()
            .map(|&(name, ty, byte_offset)| FieldDef {
                name: name.to_owned(),
                ty,
                bit_size: None,
                byte_offset,
                bit_offset: 0,
            })
            .collect(),
        row_size,
        complete: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_paramdex_xml_with_bitfields_and_round_trips_row() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <PARAMDEF>
          <ParamType>SAMPLE_PARAM_ST</ParamType>
          <DataVersion>1</DataVersion>
          <Fields>
            <Field Def="s16 hp = 100" />
            <Field Def="u8 flagA:1 = 0" />
            <Field Def="u8 flagB:3 = 0" />
            <Field Def="dummy8 pad:4" />
            <Field Def="u8 level" />
            <Field Def="f32 scale = 1.0" />
            <Field Def="fixstr tag[4]" />
          </Fields>
        </PARAMDEF>"#;
        let def = ParamDef::parse_xml(xml).unwrap();
        assert_eq!(def.param_type, "SAMPLE_PARAM_ST");
        assert_eq!(def.row_size, 12);
        let mut row = vec![0u8; 12];
        def.write_field(&mut row, &def.fields[0], &FieldValue::Int(-25))
            .unwrap();
        def.write_field(&mut row, &def.fields[1], &FieldValue::Uint(1))
            .unwrap();
        def.write_field(&mut row, &def.fields[2], &FieldValue::Uint(5))
            .unwrap();
        def.write_field(&mut row, &def.fields[4], &FieldValue::Uint(7))
            .unwrap();
        def.write_field(&mut row, &def.fields[5], &FieldValue::Float(2.5))
            .unwrap();
        def.write_field(&mut row, &def.fields[6], &FieldValue::Str("abc".into()))
            .unwrap();

        assert_eq!(
            def.read_field(&row, &def.fields[0]).unwrap(),
            FieldValue::Int(-25)
        );
        assert_eq!(
            def.read_field(&row, &def.fields[1]).unwrap(),
            FieldValue::Uint(1)
        );
        assert_eq!(
            def.read_field(&row, &def.fields[2]).unwrap(),
            FieldValue::Uint(5)
        );
        assert_eq!(
            def.read_field(&row, &def.fields[4]).unwrap(),
            FieldValue::Uint(7)
        );
        assert_eq!(
            def.read_field(&row, &def.fields[5]).unwrap(),
            FieldValue::Float(2.5)
        );
        assert_eq!(
            def.read_field(&row, &def.fields[6]).unwrap(),
            FieldValue::Str("abc".into())
        );
    }
}
