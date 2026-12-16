use super::*;

#[inline(always)]
fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    let end = at.checked_add(4).context("MSB offset overflow")?;
    let b = data.get(at..end).context("truncated MSB")?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[inline(always)]
fn f32_at(data: &[u8], at: usize) -> Result<f32> {
    Ok(f32::from_bits(u32_at(data, at)?))
}

#[inline(always)]
fn vec3_at(data: &[u8], at: usize) -> Result<Vec3> {
    Ok(Vec3::new(
        f32_at(data, at)?,
        f32_at(data, at + 4)?,
        f32_at(data, at + 8)?,
    ))
}

#[inline(always)]
fn offset(data: &[u8], at: usize, wide: bool) -> Result<usize> {
    let val = if wide {
        let end = at.checked_add(8).context("MSB offset overflow")?;
        let b = data.get(at..end).context("truncated MSB")?;
        u64::from_le_bytes(b.try_into()?)
    } else {
        u64::from(u32_at(data, at)?)
    };
    let val = usize::try_from(val)?;
    ensure!(val <= data.len(), "MSB offset outside file");
    Ok(val)
}

#[inline]
fn raw_text(data: &[u8], at: usize, wide: bool) -> Result<&[u8]> {
    let tail = data.get(at..).context("MSB string outside file")?;
    if wide {
        let len = find_utf16_nul(tail).context("unterminated MSB string")?;
        Ok(&tail[..len])
    } else {
        let end = memchr::memchr(0, tail).context("unterminated MSB string")?;
        Ok(&tail[..end])
    }
}

#[inline]
fn decode_msb_string(data: &[u8], at: usize, wide: bool) -> String {
    let Ok(raw) = raw_text(data, at, wide) else {
        return String::new();
    };
    if wide {
        decode_utf16le(raw)
    } else {
        shift_jis(raw)
    }
}

#[inline]
fn raw_eq_ascii(raw: &[u8], wide: bool, expected: &[u8]) -> bool {
    if wide {
        raw.len() == expected.len() * 2
            && raw
                .as_chunks::<2>()
                .0
                .iter()
                .zip(expected)
                .all(|(c, &e)| c[1] == 0 && c[0] == e)
    } else {
        raw == expected
    }
}

pub(super) fn parse_msb(data: &[u8], title: Title) -> Result<ParsedMsb> {
    // DS2's MSB2 shares DS3's 64-bit offsets and UTF-16 names, with a
    // narrower part header: type byte at 0x08, model at 0x0C, position at 0x10.
    let ds2 = title == Title::DarkSouls2Scholar;
    let wide = ds2 || matches!(title, Title::DarkSouls3 | Title::EldenRing);
    ensure!(!wide || data.starts_with(b"MSB "), "invalid MSB header");
    let width = if wide { 8 } else { 4 };
    let er = title == Title::EldenRing;

    let part_type_off = if er {
        12
    } else if wide {
        8
    } else {
        4
    };
    let part_model_off = if er {
        20
    } else if ds2 {
        12
    } else if wide {
        16
    } else {
        12
    };
    let part_pos_off = if ds2 {
        0x10
    } else if wide {
        0x20
    } else {
        0x14
    };

    let mut table = if wide { 16 } else { 0 };
    let mut models: Vec<String> = Vec::new();
    let mut parts: Vec<MsbPart> = Vec::new();
    let mut regions: Vec<MapRegion> = Vec::new();

    for _ in 0..32 {
        let count = u32_at(data, table + if wide { 4 } else { 8 })? as usize;
        ensure!(count > 0, "empty MSB offset table");
        let name_at = offset(data, table + if wide { 8 } else { 4 }, wide)?;
        let name_raw = raw_text(data, name_at, wide)?;
        let entries = table + if wide { 16 } else { 12 };
        ensure!(
            count <= data.len().saturating_sub(entries) / width,
            "truncated MSB offset table"
        );

        if raw_eq_ascii(name_raw, wide, b"MODEL_PARAM_ST") {
            models.reserve(count - 1);
            for i in 0..count - 1 {
                let base = offset(data, entries + i * width, wide)?;
                let name_off = offset(data, base, wide)?;
                let name = decode_msb_string(data, base.saturating_add(name_off), wide);
                models.push(name);
            }
        } else if raw_eq_ascii(name_raw, wide, b"PARTS_PARAM_ST") {
            parts.reserve(count - 1);
            for i in 0..count - 1 {
                let base = offset(data, entries + i * width, wide)?;
                let kind = if ds2 {
                    u32::from(
                        *data
                            .get(base + part_type_off)
                            .context("truncated MSB part")?,
                    )
                } else {
                    u32_at(data, base + part_type_off)?
                };
                let layer = match kind {
                    0 => MapLayers::MAP_PIECES,
                    // Skip DummyObject/DummyAsset (9) — invisible cutscene/event placeholders.
                    1 | 13 => MapLayers::OBJECTS,
                    2 => MapLayers::ENEMIES,
                    5 | 11 => MapLayers::COLLISIONS,
                    _ => continue,
                };
                let model_idx = u32_at(data, base + part_model_off)? as usize;
                let Some(model_name) = models.get(model_idx) else {
                    continue;
                };
                if model_name.is_empty() {
                    continue;
                }
                let position = vec3_at(data, base + part_pos_off)?;
                let rotation_deg = vec3_at(data, base + part_pos_off + 12)?;
                let scale = vec3_at(data, base + part_pos_off + 24)?;
                let name_off = offset(data, base, wide)?;
                let name = decode_msb_string(data, base.saturating_add(name_off), wide);
                parts.push(MsbPart {
                    name,
                    layer,
                    model_name: model_name.clone(),
                    position,
                    rotation_deg,
                    scale,
                });
            }
        } else if raw_eq_ascii(name_raw, wide, b"POINT_PARAM_ST") {
            regions.reserve(count - 1);
            let shape_type_off = if wide { 16 } else { 12 };
            let pos_off = if ds2 {
                0x10
            } else if wide {
                20
            } else {
                16
            };
            let shape_data_off_field = if ds2 {
                0x30
            } else if wide {
                0x48
            } else {
                0x30
            };
            let entity_data_off_field = if ds2 {
                None
            } else if wide {
                Some(0x50)
            } else {
                Some(0x34)
            };
            for i in 0..count - 1 {
                let base = offset(data, entries + i * width, wide)?;
                let shape_type = if ds2 {
                    match data.get(base + 0x0A) {
                        Some(&b) => u32::from(b),
                        None => continue,
                    }
                } else {
                    let Ok(st) = u32_at(data, base + shape_type_off) else {
                        continue;
                    };
                    st
                };
                let Ok(position) = vec3_at(data, base + pos_off) else {
                    continue;
                };
                let Ok(rotation_deg) = vec3_at(data, base + pos_off + 12) else {
                    continue;
                };
                let shape_rel = offset(data, base + shape_data_off_field, wide).unwrap_or(0);
                let shape_at = base.saturating_add(shape_rel);
                let finite_pos = |v: f32, fallback: f32| {
                    if v.is_finite() && v > 0.0 && v < 10_000.0 {
                        v.max(0.25)
                    } else {
                        fallback
                    }
                };
                let shape = match shape_type {
                    1 | 2 if shape_rel > 0 && shape_at + 4 <= data.len() => RegionShape::Sphere {
                        radius: finite_pos(f32_at(data, shape_at).unwrap_or(1.0), 1.0),
                    },
                    3 if shape_rel > 0 && shape_at + 8 <= data.len() => RegionShape::Cylinder {
                        radius: finite_pos(f32_at(data, shape_at).unwrap_or(1.0), 1.0),
                        height: finite_pos(f32_at(data, shape_at + 4).unwrap_or(2.0), 2.0),
                    },
                    4 if shape_rel > 0 && shape_at + 8 <= data.len() => RegionShape::Box {
                        width: finite_pos(f32_at(data, shape_at).unwrap_or(2.0), 2.0),
                        depth: finite_pos(f32_at(data, shape_at + 4).unwrap_or(2.0), 2.0),
                        height: 0.5,
                    },
                    5 if shape_rel > 0 && shape_at + 12 <= data.len() => RegionShape::Box {
                        width: finite_pos(f32_at(data, shape_at).unwrap_or(2.0), 2.0),
                        depth: finite_pos(f32_at(data, shape_at + 4).unwrap_or(2.0), 2.0),
                        height: finite_pos(f32_at(data, shape_at + 8).unwrap_or(2.0), 2.0),
                    },
                    _ => RegionShape::Point,
                };
                let msb_hint = if !ds2 && wide {
                    u32_at(data, base + 8)
                        .ok()
                        .and_then(|raw_ty| msb_region_type(title, raw_ty))
                } else {
                    None
                };
                let entity_id = entity_data_off_field.and_then(|off_field| {
                    let rel = offset(data, base + off_field, wide).ok()?;
                    if rel == 0 {
                        return None;
                    }
                    let id = u32_at(data, base.saturating_add(rel)).ok()?;
                    (id > 0 && id < i32::MAX as u32).then_some(id)
                });
                let name_off = offset(data, base, wide).unwrap_or(0);
                let raw_name = decode_msb_string(data, base.saturating_add(name_off), wide);
                if let Some((name, kind)) =
                    humanize_region(&raw_name, &shape, msb_hint, regions.len() + 1)
                {
                    regions.push(MapRegion {
                        name,
                        raw_name,
                        kind,
                        msb_type: msb_hint.map(|(lbl, _)| lbl),
                        entity_id,
                        position,
                        rotation_deg,
                        shape,
                    });
                }
            }
        }

        let next = offset(data, entries + (count - 1) * width, wide)?;
        if next == 0 {
            return Ok(ParsedMsb { parts, regions });
        }
        table = next;
    }
    anyhow::bail!("MSB table cycle or too many tables")
}
