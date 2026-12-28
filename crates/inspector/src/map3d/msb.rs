//! The map studio binary: which models a map uses, where its parts stand, and
//! its regions.
use super::region::{humanize_region, msb_region_type};
use super::{MapLayers, MapRegion, RegionShape};
use crate::Title;
use crate::msb::{offset, raw_eq_ascii, raw_text, u32_at};
use anyhow::{Context, Result, ensure};
use veyveytool_formats::budget::Budget;
use veyveytool_formats::reader::{decode_utf16le, shift_jis};
use veyveytool_viewport::glam::Vec3;

#[derive(Clone, Debug)]
pub(super) struct MsbPart {
    pub name: String,
    pub layer: u32,
    pub model_name: String,
    pub position: Vec3,
    pub rotation_deg: Vec3,
    pub scale: Vec3,
}

pub(super) struct ParsedMsb {
    pub parts: Vec<MsbPart>,
    pub regions: Vec<MapRegion>,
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

/// Where one game's MSB keeps the fields read here.
#[derive(Clone, Copy)]
struct Layout {
    title: Title,
    /// 64-bit offsets and UTF-16 names, behind an `MSB ` header.
    wide: bool,
    /// One-byte type fields.
    narrow_types: bool,
    /// Offsets in a part; rotation and scale follow the position.
    part_type: usize,
    part_model: usize,
    part_position: usize,
    /// Offset of the part's `EntityData` relative offset (MSBE: +0x60), where
    /// shadow-only (`+0x14`) and reflection-only (`+0x15`) proxy flags live.
    part_entity_data: Option<usize>,
    /// Offsets in a region; the rotation follows the position.
    region_shape: usize,
    region_position: usize,
    region_shape_data: usize,
    /// Where the offset of a region's own data is, and the place of its
    /// number in there: Dark Souls III put the part it belongs to first.
    region_entity: Option<(usize, usize)>,
}

impl Layout {
    fn of(title: Title) -> Self {
        let narrow = Self {
            title,
            wide: false,
            narrow_types: false,
            part_type: 4,
            part_model: 12,
            part_position: 0x14,
            part_entity_data: None,
            region_shape: 12,
            region_position: 16,
            region_shape_data: 0x30,
            region_entity: Some((0x34, 0)),
        };
        let ds3 = Self {
            wide: true,
            part_type: 8,
            part_model: 16,
            part_position: 0x20,
            region_shape: 16,
            region_position: 20,
            region_shape_data: 0x48,
            region_entity: Some((0x50, 4)),
            ..narrow
        };
        match title {
            Title::DarkSouls3 => ds3,
            Title::EldenRing => Self {
                part_type: 12,
                part_model: 20,
                part_entity_data: Some(0x60),
                ..ds3
            },
            // MSB2 shares DS3's 64-bit offsets and UTF-16 names, with
            // narrower part and region headers.
            Title::DarkSouls2Scholar => Self {
                narrow_types: true,
                part_model: 12,
                part_position: 0x10,
                region_shape: 0x0A,
                region_position: 0x10,
                region_shape_data: 0x30,
                region_entity: None,
                ..ds3
            },
            _ => narrow,
        }
    }

    fn offset_width(&self) -> usize {
        if self.wide { 8 } else { 4 }
    }
}

/// A list of entry offsets under a name such as `PARTS_PARAM_ST`.
struct Table<'a> {
    name: &'a [u8],
    offsets: usize,
    len: usize,
}

struct Msb<'a> {
    data: &'a [u8],
    layout: Layout,
    /// Bytes that entries may still take, as many can share one name.
    budget: Budget,
}

/// The largest map has a tenth of that.
const MAX_ENTRIES: usize = 64 << 20;
/// What an entry takes besides its names.
const ENTRY: usize = 128;

impl<'a> Msb<'a> {
    fn offset(&self, at: usize) -> Result<usize> {
        offset(self.data, at, self.layout.wide)
    }

    fn table(&self, at: usize) -> Result<Table<'a>> {
        let wide = self.layout.wide;
        let count = u32_at(self.data, at + if wide { 4 } else { 8 })? as usize;
        ensure!(count > 0, "empty MSB offset table");
        let name_at = self.offset(at + if wide { 8 } else { 4 })?;
        let name = raw_text(self.data, name_at, wide)?;
        let offsets = at + if wide { 16 } else { 12 };
        ensure!(
            count <= self.data.len().saturating_sub(offsets) / self.layout.offset_width(),
            "truncated MSB offset table"
        );
        // The last offset leads to the next table.
        Ok(Table {
            name,
            offsets,
            len: count - 1,
        })
    }

    fn entry(&self, table: &Table, i: usize) -> Result<usize> {
        self.offset(table.offsets + i * self.layout.offset_width())
    }

    /// How many entries of `table` there can be.
    fn room(&self, table: &Table) -> usize {
        table.len.min(self.budget.left() / ENTRY)
    }

    /// The name an entry's first field points to, relative to the entry.
    fn name(&self, base: usize) -> Result<String> {
        self.text(base.saturating_add(self.offset(base)?))
    }

    /// The text at `at`, empty where there is none.
    fn text(&self, at: usize) -> Result<String> {
        let wide = self.layout.wide;
        let raw = raw_text(self.data, at, wide).unwrap_or_default();
        self.budget.take(ENTRY + raw.len())?;
        Ok(if wide {
            decode_utf16le(raw)
        } else {
            shift_jis(raw)
        })
    }

    fn kind(&self, at: usize) -> Result<u32> {
        if self.layout.narrow_types {
            Ok((*self.data.get(at).context("truncated MSB part")?).into())
        } else {
            u32_at(self.data, at)
        }
    }

    /// The part at `base`; `None` for kinds the map doesn't show and parts
    /// without a model.
    fn part(&self, base: usize, models: &[String]) -> Result<Option<MsbPart>> {
        let layer = match self.kind(base + self.layout.part_type)? {
            0 => MapLayers::MAP_PIECES,
            // Skip DummyObject/DummyAsset (9) — invisible cutscene/event placeholders.
            1 | 13 => MapLayers::OBJECTS,
            2 => MapLayers::ENEMIES,
            5 | 11 => MapLayers::COLLISIONS,
            _ => return Ok(None),
        };
        if matches!(layer, MapLayers::MAP_PIECES | MapLayers::OBJECTS)
            && self.is_non_main_camera_proxy(base)
        {
            return Ok(None);
        }
        let model = u32_at(self.data, base + self.layout.part_model)? as usize;
        let Some(model_name) = models.get(model).filter(|name| !name.is_empty()) else {
            return Ok(None);
        };
        self.budget.take(model_name.len())?;
        let place = base + self.layout.part_position;
        Ok(Some(MsbPart {
            position: vec3_at(self.data, place)?,
            rotation_deg: vec3_at(self.data, place + 12)?,
            scale: vec3_at(self.data, place + 24)?,
            name: self.name(base)?,
            layer,
            model_name: model_name.clone(),
        }))
    }

    /// Elden Ring marks shadow-only (`isShadowOnly`, +0x14) and
    /// reflection-camera-only (`drawOnlyReflectCam`, +0x15) stand-in meshes in
    /// each part's `EntityData` block. Those are plain low-poly proxy boxes
    /// (such as Castle Sol's `m515704`) and must not be drawn in the main view.
    fn is_non_main_camera_proxy(&self, base: usize) -> bool {
        let Some(at) = self.layout.part_entity_data else {
            return false;
        };
        let Ok(rel) = self.offset(base + at) else {
            return false;
        };
        if rel == 0 {
            return false;
        }
        let Some(ent) = base.checked_add(rel) else {
            return false;
        };
        let shadow_only = ent
            .checked_add(0x14)
            .and_then(|p| self.data.get(p))
            .copied()
            .unwrap_or(0)
            != 0;
        let reflect_only = ent
            .checked_add(0x15)
            .and_then(|p| self.data.get(p))
            .copied()
            .unwrap_or(0)
            != 0;
        shadow_only || reflect_only
    }

    /// The region at `base`, the map's `number`th; `None` for cut short or
    /// unused ones.
    fn region(&self, base: usize, number: usize) -> Result<Option<MapRegion>> {
        let layout = &self.layout;
        let place = base + layout.region_position;
        let (Ok(shape_type), Ok(position), Ok(rotation_deg)) = (
            self.kind(base + layout.region_shape),
            vec3_at(self.data, place),
            vec3_at(self.data, place + 12),
        ) else {
            return Ok(None);
        };
        let shape = self.shape(base, shape_type);
        // Only MSB3 and MSBE type their regions.
        let msb_hint = (layout.wide && !layout.narrow_types)
            .then(|| u32_at(self.data, base + 8).ok())
            .flatten()
            .and_then(|kind| msb_region_type(layout.title, kind));
        // An unreadable offset counts as 0.
        let raw_name = self.text(base.saturating_add(self.offset(base).unwrap_or(0)))?;
        let Some((name, kind)) = humanize_region(&raw_name, &shape, msb_hint, number) else {
            return Ok(None);
        };
        Ok(Some(MapRegion {
            name,
            raw_name,
            kind,
            msb_type: msb_hint.map(|(label, _)| label),
            entity_id: self.entity_id(base),
            position,
            rotation_deg,
            shape,
        }))
    }

    fn shape(&self, base: usize, kind: u32) -> RegionShape {
        let data = self
            .offset(base + self.layout.region_shape_data)
            .ok()
            .filter(|&rel| rel > 0)
            .map(|rel| base.saturating_add(rel));
        let dimension = |at: usize, i: usize, fallback: f32| match f32_at(self.data, at + i * 4) {
            Ok(v) if v.is_finite() && v > 0.0 && v < 10_000.0 => v.max(0.25),
            _ => fallback,
        };
        let with = |fields: usize| data.filter(|at| at + fields * 4 <= self.data.len());
        match kind {
            1 | 2 => with(1).map(|at| RegionShape::Sphere {
                radius: dimension(at, 0, 1.0),
            }),
            3 => with(2).map(|at| RegionShape::Cylinder {
                radius: dimension(at, 0, 1.0),
                height: dimension(at, 1, 2.0),
            }),
            4 => with(2).map(|at| RegionShape::Box {
                width: dimension(at, 0, 2.0),
                depth: dimension(at, 1, 2.0),
                height: 0.5,
            }),
            5 => with(3).map(|at| RegionShape::Box {
                width: dimension(at, 0, 2.0),
                depth: dimension(at, 1, 2.0),
                height: dimension(at, 2, 2.0),
            }),
            _ => None,
        }
        .unwrap_or(RegionShape::Point)
    }

    fn entity_id(&self, base: usize) -> Option<u32> {
        let (at, field) = self.layout.region_entity?;
        let rel = self.offset(base + at).ok()?;
        if rel == 0 {
            return None;
        }
        let id = u32_at(self.data, base.saturating_add(rel + field)).ok()?;
        (id > 0 && id < i32::MAX as u32).then_some(id)
    }
}

pub(super) fn parse_msb(data: &[u8], title: Title) -> Result<ParsedMsb> {
    let msb = Msb {
        data,
        layout: Layout::of(title),
        budget: Budget::new(MAX_ENTRIES),
    };
    let wide = msb.layout.wide;
    ensure!(!wide || data.starts_with(b"MSB "), "invalid MSB header");
    let mut models: Vec<String> = Vec::new();
    let mut parts: Vec<MsbPart> = Vec::new();
    let mut regions: Vec<MapRegion> = Vec::new();
    let mut at = if wide { 16 } else { 0 };
    for _ in 0..32 {
        let table = msb.table(at)?;
        let entries = 0..table.len;
        if raw_eq_ascii(table.name, wide, b"MODEL_PARAM_ST") {
            models.reserve(msb.room(&table));
            for i in entries {
                models.push(msb.name(msb.entry(&table, i)?)?);
            }
        } else if raw_eq_ascii(table.name, wide, b"PARTS_PARAM_ST") {
            parts.reserve(msb.room(&table));
            for i in entries {
                parts.extend(msb.part(msb.entry(&table, i)?, &models)?);
            }
        } else if raw_eq_ascii(table.name, wide, b"POINT_PARAM_ST") {
            regions.reserve(msb.room(&table));
            for i in entries {
                regions.extend(msb.region(msb.entry(&table, i)?, regions.len() + 1)?);
            }
        }
        at = msb.entry(&table, table.len)?;
        if at == 0 {
            return Ok(ParsedMsb { parts, regions });
        }
    }
    anyhow::bail!("MSB table cycle or too many tables")
}

#[cfg(test)]
mod tests {
    use super::super::region::RegionKind;
    use super::{Layout, MapLayers, ParsedMsb, RegionShape, Title, parse_msb};
    use veyveytool_viewport::glam::Vec3;

    /// Builds an MSB the way `layout`'s game stores one.
    struct Builder {
        layout: Layout,
        /// Table names and their entries, as (bytes, name) with the entry's
        /// own offsets already relative.
        tables: Vec<(&'static str, Vec<Vec<u8>>)>,
    }

    impl Builder {
        fn new(title: Title) -> Self {
            Self {
                layout: Layout::of(title),
                tables: Vec::new(),
            }
        }

        fn text(&self, s: &str) -> Vec<u8> {
            if self.layout.wide {
                s.encode_utf16()
                    .chain([0])
                    .flat_map(u16::to_le_bytes)
                    .collect()
            } else {
                [s.as_bytes(), &[0]].concat()
            }
        }

        fn put_offset(&self, bytes: &mut [u8], at: usize, value: usize) {
            let width = self.layout.offset_width();
            bytes[at..at + width].copy_from_slice(&(value as u64).to_le_bytes()[..width]);
        }

        fn put_kind(&self, bytes: &mut [u8], at: usize, value: u32) {
            let width = if self.layout.narrow_types { 1 } else { 4 };
            bytes[at..at + width].copy_from_slice(&value.to_le_bytes()[..width]);
        }

        /// An entry of 0x100 bytes followed by its name.
        fn entry(&self, name: &str) -> Vec<u8> {
            let mut bytes = vec![0u8; 0x100];
            self.put_offset(&mut bytes, 0, 0x100);
            bytes.extend(self.text(name));
            bytes
        }

        fn models(mut self, names: &[&str]) -> Self {
            let entries = names.iter().map(|n| self.entry(n)).collect();
            self.tables.push(("MODEL_PARAM_ST", entries));
            self
        }

        fn parts(mut self, parts: &[(&str, u32, u32)]) -> Self {
            let entries = parts
                .iter()
                .map(|&(name, kind, model)| {
                    let mut bytes = self.entry(name);
                    self.put_kind(&mut bytes, self.layout.part_type, kind);
                    let at = self.layout.part_model;
                    bytes[at..at + 4].copy_from_slice(&model.to_le_bytes());
                    for i in 0..9 {
                        let at = self.layout.part_position + i * 4;
                        bytes[at..at + 4].copy_from_slice(&(i as f32 + 1.0).to_le_bytes());
                    }
                    bytes
                })
                .collect();
            self.tables.push(("PARTS_PARAM_ST", entries));
            self
        }

        fn regions(mut self, regions: &[(&str, u32, [f32; 3], u32)]) -> Self {
            let entries = regions
                .iter()
                .map(|&(name, shape, size, entity)| {
                    let mut bytes = self.entry(name);
                    self.put_kind(&mut bytes, self.layout.region_shape, shape);
                    self.put_offset(&mut bytes, self.layout.region_shape_data, 0x80);
                    for (i, v) in size.into_iter().enumerate() {
                        bytes[0x80 + i * 4..][..4].copy_from_slice(&v.to_le_bytes());
                    }
                    if let Some((at, field)) = self.layout.region_entity {
                        self.put_offset(&mut bytes, at, 0x90);
                        bytes[0x90 + field..][..4].copy_from_slice(&entity.to_le_bytes());
                    }
                    for i in 0..6 {
                        let at = self.layout.region_position + i * 4;
                        bytes[at..at + 4].copy_from_slice(&(i as f32).to_le_bytes());
                    }
                    bytes
                })
                .collect();
            self.tables.push(("POINT_PARAM_ST", entries));
            self
        }

        fn build(&self) -> Vec<u8> {
            let (wide, width) = (self.layout.wide, self.layout.offset_width());
            let mut out = if wide {
                [b"MSB ".as_slice(), &[0; 12]].concat()
            } else {
                Vec::new()
            };
            let last = self.tables.len() - 1;
            for (t, (name, entries)) in self.tables.iter().enumerate() {
                let start = out.len();
                let offsets = start + if wide { 16 } else { 12 };
                out.resize(offsets + (entries.len() + 1) * width, 0);
                let count = start + if wide { 4 } else { 8 };
                out[count..count + 4].copy_from_slice(&(entries.len() as u32 + 1).to_le_bytes());
                let name_at = out.len();
                self.put_offset(&mut out, start + if wide { 8 } else { 4 }, name_at);
                out.extend(self.text(name));
                for (i, entry) in entries.iter().enumerate() {
                    let at = out.len();
                    self.put_offset(&mut out, offsets + i * width, at);
                    out.extend(entry);
                }
                if t < last {
                    let next = out.len();
                    self.put_offset(&mut out, offsets + entries.len() * width, next);
                }
            }
            out
        }

        fn parse(&self) -> ParsedMsb {
            parse_msb(&self.build(), self.layout.title).unwrap()
        }
    }

    const TITLES: [Title; 4] = [
        Title::DarkSoulsRemastered,
        Title::DarkSouls2Scholar,
        Title::DarkSouls3,
        Title::EldenRing,
    ];

    #[test]
    fn parts_name_their_model_and_place_in_every_game() {
        for title in TITLES {
            let msb = Builder::new(title)
                .models(&["m2000B1", "o1234"])
                .parts(&[("floor", 0, 0), ("crate", 1, 1)])
                .parse();
            let [floor, object] = &msb.parts[..] else {
                panic!("{title:?}: {} parts", msb.parts.len());
            };
            assert_eq!((&*floor.name, &*floor.model_name), ("floor", "m2000B1"));
            assert_eq!(floor.layer, MapLayers::MAP_PIECES);
            assert_eq!(floor.position, Vec3::new(1.0, 2.0, 3.0), "{title:?}");
            assert_eq!(floor.rotation_deg, Vec3::new(4.0, 5.0, 6.0));
            assert_eq!(floor.scale, Vec3::new(7.0, 8.0, 9.0));
            assert_eq!((&*object.model_name, object.layer), ("o1234", 1 << 1));
        }
    }

    #[test]
    fn placeholders_and_parts_without_a_model_are_left_out() {
        let msb = Builder::new(Title::DarkSouls3)
            .models(&["c1000", ""])
            .parts(&[
                ("dummy", 9, 0),
                ("nameless", 1, 1),
                ("dangling", 1, 7),
                ("enemy", 2, 0),
                ("collision", 5, 0),
            ])
            .parse();
        let kept: Vec<_> = msb.parts.iter().map(|p| (&*p.name, p.layer)).collect();
        let expected = [
            ("enemy", MapLayers::ENEMIES),
            ("collision", MapLayers::COLLISIONS),
        ];
        assert_eq!(kept, expected);
    }

    #[test]
    fn elden_ring_shadow_and_reflection_proxies_are_skipped() {
        let mut builder = Builder::new(Title::EldenRing).models(&["m515700", "m515704", "AEG220"]);
        let make_part = |name: &str, kind: u32, model: u32, shadow: u8, reflect: u8| {
            let mut bytes = builder.entry(name);
            builder.put_kind(&mut bytes, builder.layout.part_type, kind);
            let at = builder.layout.part_model;
            bytes[at..at + 4].copy_from_slice(&model.to_le_bytes());
            // Put EntityData at relative offset 0x80 inside the 0x100-byte entry.
            builder.put_offset(&mut bytes, 0x60, 0x80);
            bytes[0x80 + 0x14] = shadow;
            bytes[0x80 + 0x15] = reflect;
            bytes
        };
        builder.tables.push((
            "PARTS_PARAM_ST",
            vec![
                make_part("m515700_0000", 0, 0, 0, 0),
                make_part("m515704_0000", 0, 1, 1, 1),
                make_part("m515704_shadow", 0, 1, 1, 0),
                make_part("m515704_reflect", 0, 1, 0, 1),
                make_part("AEG220_515_shadow", 13, 2, 1, 0),
                make_part("AEG220_real", 13, 2, 0, 0),
            ],
        ));
        let msb = builder.parse();
        let kept: Vec<_> = msb.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(kept, ["m515700_0000", "AEG220_real"]);
    }

    #[test]
    fn regions_read_their_shape_and_entity() {
        for title in TITLES {
            let msb = Builder::new(title)
                .regions(&[
                    ("boss_fog", 5, [4.0, 5.0, 6.0], 1_002_500),
                    ("boss_area", 3, [2.0, 9.0, 0.0], 0),
                    ("boss_warp", 2, [f32::NAN, 0.0, 0.0], u32::MAX),
                    ("boss_flat", 4, [0.01, 20_000.0, 0.0], 5),
                    ("boss_point", 0, [4.0, 5.0, 6.0], 6),
                ])
                .parse();
            let shapes: Vec<_> = msb.regions.iter().map(|r| r.shape.clone()).collect();
            let size = |width, depth, height| RegionShape::Box {
                width,
                depth,
                height,
            };
            let expected = [
                size(4.0, 5.0, 6.0),
                RegionShape::Cylinder {
                    radius: 2.0,
                    height: 9.0,
                },
                // Broken sizes fall back, tiny ones stay visible.
                RegionShape::Sphere { radius: 1.0 },
                size(0.25, 2.0, 0.5),
                RegionShape::Point,
            ];
            assert_eq!(shapes, expected, "{title:?}");
            assert_eq!(msb.regions[0].position, Vec3::new(0.0, 1.0, 2.0));
            assert_eq!(msb.regions[0].rotation_deg, Vec3::new(3.0, 4.0, 5.0));
            assert!(msb.regions.iter().all(|r| r.kind == RegionKind::Boss));
            let ids: Vec<_> = msb.regions.iter().map(|r| r.entity_id).collect();
            let expected = if title == Title::DarkSouls2Scholar {
                [None; 5]
            } else {
                [Some(1_002_500), None, None, Some(5), Some(6)]
            };
            assert_eq!(ids, expected, "{title:?}");
        }
    }

    #[test]
    fn unused_regions_dont_use_up_a_number() {
        let msb = Builder::new(Title::DarkSouls3)
            .regions(&[
                ("unused 1", 0, [0.0; 3], 0),
                ("ボス霧", 0, [0.0; 3], 0),
                ("ボス霧", 0, [0.0; 3], 0),
            ])
            .parse();
        let names: Vec<_> = msb.regions.iter().map(|r| &*r.name).collect();
        assert_eq!(names, ["Boss fog gate #1", "Boss fog gate #2"]);
        assert_eq!(msb.regions[0].raw_name, "ボス霧");
    }

    #[test]
    fn cut_short_files_are_errors_not_panics() {
        for title in TITLES {
            let whole = Builder::new(title)
                .models(&["m1000"])
                .parts(&[("floor", 0, 0)])
                .regions(&[("boss", 5, [1.0; 3], 1)])
                .build();
            parse_msb(&whole, title).unwrap();
            // Up to the only region, which is left out when cut short.
            let region = whole.len() - Builder::new(title).entry("boss").len();
            for len in 0..region {
                assert!(parse_msb(&whole[..len], title).is_err(), "{title:?} {len}");
            }
            for len in region..region + 0x20 {
                let msb = parse_msb(&whole[..len], title).unwrap();
                assert_eq!((msb.parts.len(), msb.regions.len()), (1, 0));
            }
        }
    }

    #[test]
    fn damaged_files_are_read_or_refused() {
        for title in TITLES {
            let whole = Builder::new(title)
                .models(&["m1000", "c1000"])
                .parts(&[("floor", 0, 0), ("enemy", 2, 1)])
                .regions(&[("boss", 5, [1.0; 3], 1), ("fog", 2, [1.0; 3], 0)])
                .build();
            for at in (0..whole.len() - 4).step_by(4) {
                for value in [
                    0,
                    1,
                    0x40,
                    whole.len() as u32 - 1,
                    i32::MAX as u32,
                    u32::MAX,
                ] {
                    let mut damaged = whole.clone();
                    damaged[at..at + 4].copy_from_slice(&value.to_le_bytes());
                    let _ = parse_msb(&damaged, title);
                }
            }
        }
    }

    #[test]
    fn many_entries_sharing_a_long_name_are_refused() {
        let long = "x".repeat(20_000);
        for title in TITLES {
            let mut builder = Builder::new(title).models(&["m1000"]);
            builder = builder.parts(&vec![("", 0, 0); 5_000]);
            let mut data = builder.build();
            parse_msb(&data, title).unwrap();
            let name = data.len();
            data.extend(builder.text(&long));
            // Every part, entries of the same size at the end, gets that name.
            let size = Builder::new(title).entry("").len();
            for i in 1..=5_000 {
                let at = name - i * size;
                builder.put_offset(&mut data, at, name - at);
            }
            let error = parse_msb(&data, title).err().unwrap().to_string();
            assert!(error.contains("too often"), "{error}");
        }
    }

    #[test]
    fn a_table_leading_to_itself_ends() {
        let builder = Builder::new(Title::DarkSouls3).models(&["m1000"]);
        let mut data = builder.build();
        // The table's last offset: back to the table.
        data[40..48].copy_from_slice(&16u64.to_le_bytes());
        let error = |data: &[u8]| {
            parse_msb(data, Title::DarkSouls3)
                .err()
                .unwrap()
                .to_string()
        };
        assert_eq!(error(&data), "MSB table cycle or too many tables");
        data[0] = b'X';
        assert_eq!(error(&data), "invalid MSB header");
    }
}
