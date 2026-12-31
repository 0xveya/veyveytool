//! Lossless CSV and TOML export/import for binary `.param` tables, using
//! [`ParamDef`] field names where available and raw hex fallback otherwise.
use crate::paramdef::{FieldDef, FieldType, FieldValue, ParamDef};
use crate::table::{ParamMeta, ParamRow, ParamTable};
use anyhow::{Context, Result, bail, ensure};
use std::fmt::Write as _;

const CSV_META_PREFIX: &str = "# veyveytool-param ";

/// Export a [`ParamTable`] to RFC 4180 CSV with a metadata comment on line 1.
pub fn to_csv(table: &ParamTable, def: Option<&ParamDef>) -> Result<String> {
    let mut out = String::new();
    let meta_json = serde_json::to_string(&table.meta)?;
    let _ = writeln!(out, "{CSV_META_PREFIX}{meta_json}");

    let needs_raw = def.is_none_or(|d| !d.complete || d.row_size != table.meta.row_size);
    out.push_str("id,name");
    if let Some(d) = def {
        for f in &d.fields {
            out.push(',');
            push_csv_cell(&mut out, &f.name);
        }
    }
    if needs_raw {
        out.push_str(",_raw");
    }
    out.push('\n');

    for row in &table.rows {
        let _ = write!(out, "{},", row.id);
        match &row.name {
            Some(name) => push_csv_cell(&mut out, name),
            None => out.push_str("<null>"),
        }
        if let Some(d) = def {
            for f in &d.fields {
                out.push(',');
                let val = d.read_field(&row.data, f)?;
                push_csv_cell(&mut out, &format_value(&val));
            }
        }
        if needs_raw {
            out.push(',');
            encode_hex(&mut out, &row.data);
        }
        out.push('\n');
    }
    Ok(out)
}

/// Parse a CSV exported by [`to_csv`] back into a binary [`ParamTable`].
pub fn from_csv(text: &str, def: Option<&ParamDef>) -> Result<ParamTable> {
    let mut lines = text.lines();
    let first = lines.next().context("empty PARAM CSV")?;
    let meta_str = first
        .strip_prefix(CSV_META_PREFIX)
        .context("CSV is missing `# veyveytool-param ...` header")?;
    let meta: ParamMeta = serde_json::from_str(meta_str).context("parse PARAM CSV metadata")?;
    let rest_start = first.len() + usize::from(text[first.len()..].starts_with('\r')) + 1;
    let body = text.get(rest_start..).unwrap_or("");
    let mut records = parse_csv_records(body)?;
    ensure!(!records.is_empty(), "CSV missing column header row");
    let header = records.remove(0);
    ensure!(
        header.len() >= 2 && header[0] == "id" && header[1] == "name",
        "CSV header must start with id,name"
    );

    let raw_col = header.iter().position(|c| c == "_raw");
    let field_cols: Vec<(usize, &FieldDef)> = if let Some(d) = def {
        header
            .iter()
            .enumerate()
            .skip(2)
            .filter_map(|(i, col)| d.fields.iter().find(|f| f.name == *col).map(|f| (i, f)))
            .collect()
    } else {
        Vec::new()
    };

    let mut rows = Vec::with_capacity(records.len());
    for rec in records {
        if rec.is_empty() || (rec.len() == 1 && rec[0].is_empty()) {
            continue;
        }
        let id: i32 = rec
            .first()
            .context("missing row id")?
            .parse()
            .context("parse row id")?;
        let name_cell = rec.get(1).map(String::as_str).unwrap_or("");
        let name = if name_cell == "<null>" {
            None
        } else {
            Some(name_cell.to_owned())
        };
        let mut data = if let Some(idx) = raw_col {
            let hex = rec.get(idx).map(String::as_str).unwrap_or("");
            let decoded = decode_hex(hex)?;
            ensure!(
                decoded.len() == meta.row_size,
                "row {id} _raw length {} != {}",
                decoded.len(),
                meta.row_size
            );
            decoded
        } else {
            vec![0u8; meta.row_size]
        };
        if let Some(d) = def {
            for &(col_idx, field) in &field_cols {
                if let Some(cell) = rec.get(col_idx) {
                    let val = parse_value(field, cell)
                        .with_context(|| format!("row {id} field {}", field.name))?;
                    d.write_field(&mut data, field, &val)?;
                }
            }
        }
        rows.push(ParamRow { id, name, data });
    }
    Ok(ParamTable { meta, rows })
}

/// Export a [`ParamTable`] to TOML with `[meta]` and `[[row]]` entries.
pub fn to_toml(table: &ParamTable, def: Option<&ParamDef>) -> Result<String> {
    let mut root = toml::map::Map::new();
    root.insert("meta".into(), toml::Value::try_from(&table.meta)?);
    let needs_raw = def.is_none_or(|d| !d.complete || d.row_size != table.meta.row_size);
    let mut row_vals = Vec::with_capacity(table.rows.len());
    for row in &table.rows {
        let mut map = toml::map::Map::new();
        map.insert("id".into(), toml::Value::Integer(i64::from(row.id)));
        if let Some(name) = &row.name {
            map.insert("name".into(), toml::Value::String(name.clone()));
        }
        if let Some(d) = def {
            for f in &d.fields {
                let val = d.read_field(&row.data, f)?;
                map.insert(f.name.clone(), value_to_toml(&val));
            }
        }
        if needs_raw {
            let mut hex = String::with_capacity(row.data.len() * 2);
            encode_hex(&mut hex, &row.data);
            map.insert("_raw".into(), toml::Value::String(hex));
        }
        row_vals.push(toml::Value::Table(map));
    }
    root.insert("row".into(), toml::Value::Array(row_vals));
    Ok(toml::to_string_pretty(&toml::Value::Table(root))?)
}

/// Parse a TOML exported by [`to_toml`] back into a binary [`ParamTable`].
pub fn from_toml(text: &str, def: Option<&ParamDef>) -> Result<ParamTable> {
    let doc: toml::Value = toml::from_str(text).context("parse PARAM TOML")?;
    let root = doc.as_table().context("PARAM TOML root must be a table")?;
    let meta: ParamMeta = root
        .get("meta")
        .context("PARAM TOML missing [meta]")?
        .clone()
        .try_into()
        .context("parse PARAM [meta]")?;
    let row_list = root
        .get("row")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut rows = Vec::with_capacity(row_list.len());
    for entry in row_list {
        let map = entry.as_table().context("[[row]] entry must be a table")?;
        let id = i32::try_from(
            map.get("id")
                .and_then(|v| v.as_integer())
                .context("row missing integer id")?,
        )?;
        let name = map.get("name").and_then(|v| v.as_str()).map(str::to_owned);
        let mut data = if let Some(hex) = map.get("_raw").and_then(|v| v.as_str()) {
            let decoded = decode_hex(hex)?;
            ensure!(
                decoded.len() == meta.row_size,
                "row {id} _raw length {} != {}",
                decoded.len(),
                meta.row_size
            );
            decoded
        } else {
            vec![0u8; meta.row_size]
        };
        if let Some(d) = def {
            for f in &d.fields {
                if let Some(v) = map.get(&f.name) {
                    let fv = toml_to_value(f, v)
                        .with_context(|| format!("row {id} field {}", f.name))?;
                    d.write_field(&mut data, f, &fv)?;
                }
            }
        }
        rows.push(ParamRow { id, name, data });
    }
    Ok(ParamTable { meta, rows })
}

fn value_to_toml(val: &FieldValue) -> toml::Value {
    match val {
        FieldValue::Int(i) => toml::Value::Integer(*i),
        FieldValue::Uint(u) => toml::Value::Integer(*u as i64),
        FieldValue::Float(f) => toml::Value::Float(*f),
        FieldValue::Str(s) => toml::Value::String(s.clone()),
        FieldValue::Bytes(b) => {
            let mut hex = String::with_capacity(b.len() * 2);
            encode_hex(&mut hex, b);
            toml::Value::String(hex)
        }
    }
}

fn toml_to_value(field: &FieldDef, v: &toml::Value) -> Result<FieldValue> {
    if field.bit_size.is_some() {
        let i = v.as_integer().context("expected integer for bitfield")?;
        return Ok(FieldValue::Uint(u64::try_from(i)?));
    }
    Ok(match field.ty {
        FieldType::S8 | FieldType::S16 | FieldType::S32 => {
            FieldValue::Int(v.as_integer().context("expected integer")?)
        }
        FieldType::U8 | FieldType::U16 | FieldType::U32 => {
            let i = v.as_integer().context("expected integer")?;
            FieldValue::Uint(u64::try_from(i)?)
        }
        FieldType::F32 | FieldType::F64 => {
            if let Some(f) = v.as_float() {
                FieldValue::Float(f)
            } else if let Some(i) = v.as_integer() {
                FieldValue::Float(i as f64)
            } else {
                bail!("expected float")
            }
        }
        FieldType::FixStr(_) | FieldType::FixStrW(_) => {
            FieldValue::Str(v.as_str().context("expected string")?.to_owned())
        }
        FieldType::Dummy8(_) => {
            FieldValue::Bytes(decode_hex(v.as_str().context("expected hex string")?)?)
        }
    })
}

fn format_value(val: &FieldValue) -> String {
    match val {
        FieldValue::Int(i) => i.to_string(),
        FieldValue::Uint(u) => u.to_string(),
        FieldValue::Float(f) => format!("{f}"),
        FieldValue::Str(s) => s.clone(),
        FieldValue::Bytes(b) => {
            let mut hex = String::with_capacity(b.len() * 2);
            encode_hex(&mut hex, b);
            hex
        }
    }
}

fn parse_value(field: &FieldDef, text: &str) -> Result<FieldValue> {
    if field.bit_size.is_some() {
        return Ok(FieldValue::Uint(text.trim().parse()?));
    }
    Ok(match field.ty {
        FieldType::S8 | FieldType::S16 | FieldType::S32 => FieldValue::Int(text.trim().parse()?),
        FieldType::U8 | FieldType::U16 | FieldType::U32 => FieldValue::Uint(text.trim().parse()?),
        FieldType::F32 | FieldType::F64 => FieldValue::Float(text.trim().parse()?),
        FieldType::FixStr(_) | FieldType::FixStrW(_) => FieldValue::Str(text.to_owned()),
        FieldType::Dummy8(_) => FieldValue::Bytes(decode_hex(text.trim())?),
    })
}

fn push_csv_cell(out: &mut String, cell: &str) {
    if cell.contains([',', '"', '\n', '\r']) {
        out.push('"');
        for ch in cell.chars() {
            if ch == '"' {
                out.push('"');
            }
            out.push(ch);
        }
        out.push('"');
    } else {
        out.push_str(cell);
    }
}

fn parse_csv_records(input: &str) -> Result<Vec<Vec<String>>> {
    let mut records = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut chars = input.chars().peekable();
    let mut in_quotes = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(ch);
            }
        } else {
            match ch {
                '"' if cell.is_empty() => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut cell));
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(std::mem::take(&mut cell));
                    records.push(std::mem::take(&mut row));
                }
                '\n' => {
                    row.push(std::mem::take(&mut cell));
                    records.push(std::mem::take(&mut row));
                }
                other => cell.push(other),
            }
        }
    }
    ensure!(!in_quotes, "unterminated quoted CSV field");
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        records.push(row);
    }
    Ok(records)
}

fn encode_hex(out: &mut String, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xF) as usize] as char);
    }
}

fn decode_hex(hex: &str) -> Result<Vec<u8>> {
    let bytes = hex.trim().as_bytes();
    ensure!(bytes.len().is_multiple_of(2), "odd hex length");
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => bail!("invalid hex digit {:?}", b as char),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_param_through_csv_and_toml_with_edits() {
        let xml = r#"<PARAMDEF><ParamType>FOG_BANK</ParamType><DataVersion>1</DataVersion><Fields>
            <Field Def="s16 fogBeginZ = 0" />
            <Field Def="s16 fogEndZ = 100" />
            <Field Def="f32 density = 1.0" />
        </Fields></PARAMDEF>"#;
        let def = ParamDef::parse_xml(xml).unwrap();
        let mut row0 = vec![0u8; 8];
        row0[0..2].copy_from_slice(&10i16.to_le_bytes());
        row0[2..4].copy_from_slice(&250i16.to_le_bytes());
        row0[4..8].copy_from_slice(&0.5f32.to_le_bytes());
        let table = ParamTable {
            meta: ParamMeta {
                param_type: "FOG_BANK".into(),
                param_type_pad: 0,
                unk06: 0,
                paramdef_data_version: 1,
                big_endian: false,
                format2d: 0,
                format2e: 0,
                paramdef_format_version: 1,
                row_size: 8,
                strings_offset_is_eof: false,
                strings_offset_align: 0,
                pre_data_pad: 0,
                dedup_names: false,
                trailing_hex: String::new(),
                strings_offset_override: None,
            },
            rows: vec![
                ParamRow {
                    id: 0,
                    name: Some("Default, \"fog\"".into()),
                    data: row0,
                },
                ParamRow {
                    id: 1,
                    name: None,
                    data: vec![0; 8],
                },
            ],
        };
        let orig = table.write().unwrap();

        let csv = to_csv(&table, Some(&def)).unwrap();
        assert!(csv.contains("fogBeginZ,fogEndZ,density"));
        assert!(!csv.contains("_raw"));
        let back_csv = from_csv(&csv, Some(&def)).unwrap();
        assert_eq!(back_csv.write().unwrap(), orig);

        let toml_text = to_toml(&table, Some(&def)).unwrap();
        assert!(toml_text.contains("fogBeginZ = 10"));
        let back_toml = from_toml(&toml_text, Some(&def)).unwrap();
        assert_eq!(back_toml.write().unwrap(), orig);

        // Editing a field in TOML updates the binary row bytes.
        let edited = toml_text.replace("fogEndZ = 250", "fogEndZ = 500");
        let repacked = from_toml(&edited, Some(&def)).unwrap();
        assert_eq!(
            i16::from_le_bytes([repacked.rows[0].data[2], repacked.rows[0].data[3]]),
            500
        );

        // Without a ParamDef, `_raw` round-trips byte-identically too.
        let csv_raw = to_csv(&table, None).unwrap();
        assert_eq!(from_csv(&csv_raw, None).unwrap().write().unwrap(), orig);
        let toml_raw = to_toml(&table, None).unwrap();
        assert_eq!(from_toml(&toml_raw, None).unwrap().write().unwrap(), orig);
    }
}
