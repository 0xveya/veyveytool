//! Zero-unpack in-memory browsing of binders, TPFs and regulations, plus fast
//! texture preview decoding.
use crate::kind::{FileKind, classify_path, is_container_name};
use anyhow::{Context, Result, bail};
use std::borrow::Cow;
use veyveytool_formats::{bnd, dcx};
use veyveytool_params::{Layout, decrypt_regulation};
use veyveytool_textures::{DdsInfo, dds_info, decode_dds, tpf_slices};

/// One entry inside a binder or TPF container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerEntry {
    pub index: usize,
    pub id: i32,
    pub name: String,
    pub display: String,
    pub size: u64,
    pub kind: FileKind,
    pub expandable: bool,
    pub is_texture: bool,
}

/// Decoded RGBA8 preview and original metadata of a DDS texture.
#[derive(Clone, Debug)]
pub struct TexturePreview {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub info: DdsInfo,
    pub rgba: Vec<u8>,
}

/// Detect whether `name`/`data` is an AES-encrypted DS3 or Elden Ring regulation.
pub fn detect_regulation_layout(name: &str, data: &[u8]) -> Option<Layout> {
    let base = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase();
    if data.len() <= 32 || !data.len().is_multiple_of(16) {
        return None;
    }
    if data.starts_with(b"BND3") || data.starts_with(b"BND4") || dcx::is_compressed(data) {
        return None;
    }
    if base == "regulation.bin" && decrypt_regulation(data, Layout::Er).is_ok() {
        return Some(Layout::Er);
    }
    if base == "data0.bdt" && decrypt_regulation(data, Layout::Ds3).is_ok() {
        return Some(Layout::Ds3);
    }
    None
}

fn unwrap_container<'a>(name: &str, data: &'a [u8]) -> Result<Cow<'a, [u8]>> {
    if let Some(layout) = detect_regulation_layout(name, data) {
        return Ok(Cow::Owned(decrypt_regulation(data, layout)?));
    }
    dcx::decompress_cow(data)
}

fn short_name(full: &str, fallback_index: usize) -> String {
    let tail = full.rsplit(['\\', '/']).next().unwrap_or(full);
    if tail.is_empty() {
        format!("entry_{fallback_index}")
    } else {
        tail.to_owned()
    }
}

/// List direct entries inside a BND3/BND4, split BHF3/BHF4+BDT, TPF, or encrypted regulation.
pub fn list_container(
    name: &str,
    data: &[u8],
    sibling_bdt: Option<&[u8]>,
) -> Result<Vec<ContainerEntry>> {
    let raw = unwrap_container(name, data)?;
    if raw.starts_with(b"BND3") || raw.starts_with(b"BND4") {
        let view = bnd::BinderView::parse(&raw)?;
        return Ok(view
            .entries
            .into_iter()
            .enumerate()
            .map(|(index, e)| {
                let full = e.name();
                let display = short_name(&full, index);
                let kind = classify_path(&display);
                let expandable = is_container_name(&display);
                let is_texture = display.to_ascii_lowercase().ends_with(".dds");
                ContainerEntry {
                    index,
                    id: e.id,
                    name: full,
                    display,
                    size: e.raw_data.len() as u64,
                    kind,
                    expandable,
                    is_texture,
                }
            })
            .collect());
    }
    if raw.starts_with(b"BHF3") || raw.starts_with(b"BHF4") {
        let body = sibling_bdt.context("split binder header requires its sibling .bdt file")?;
        let view = bnd::BinderView::parse_split(&raw, body)?;
        return Ok(view
            .entries
            .into_iter()
            .enumerate()
            .map(|(index, e)| {
                let full = e.name();
                let display = short_name(&full, index);
                let kind = classify_path(&display);
                let expandable = is_container_name(&display);
                let is_texture = display.to_ascii_lowercase().ends_with(".dds");
                ContainerEntry {
                    index,
                    id: e.id,
                    name: full,
                    display,
                    size: e.raw_data.len() as u64,
                    kind,
                    expandable,
                    is_texture,
                }
            })
            .collect());
    }
    if raw.starts_with(b"TPF\0") {
        let slices = tpf_slices(&raw)?;
        return Ok(slices
            .into_iter()
            .enumerate()
            .map(|(index, (tex_name, dds))| {
                let display = if tex_name.to_ascii_lowercase().ends_with(".dds") {
                    tex_name.clone()
                } else {
                    format!("{tex_name}.dds")
                };
                ContainerEntry {
                    index,
                    id: index as i32,
                    name: tex_name,
                    display,
                    size: dds.len() as u64,
                    kind: FileKind::Textures,
                    expandable: false,
                    is_texture: true,
                }
            })
            .collect());
    }
    bail!("not a supported container: {name}")
}

/// Follow a chain of nested entry indices inside a container and return `(entry_name, bytes)`.
pub fn read_entry_chain(
    name: &str,
    data: &[u8],
    sibling_bdt: Option<&[u8]>,
    chain: &[usize],
) -> Result<(String, Vec<u8>)> {
    if chain.is_empty() {
        return Ok((name.to_owned(), data.to_vec()));
    }
    let (mut cur_name, mut payload) = read_single_entry(name, data, sibling_bdt, chain[0])?;
    for &idx in &chain[1..] {
        let next = read_single_entry(&cur_name, &payload, sibling_bdt, idx)?;
        cur_name = next.0;
        payload = next.1;
    }
    Ok((cur_name, payload))
}

fn read_single_entry(
    name: &str,
    data: &[u8],
    sibling_bdt: Option<&[u8]>,
    index: usize,
) -> Result<(String, Vec<u8>)> {
    let raw = unwrap_container(name, data)?;
    if raw.starts_with(b"BND3") || raw.starts_with(b"BND4") {
        let view = bnd::BinderView::parse(&raw)?;
        let e = view
            .entries
            .get(index)
            .with_context(|| format!("entry index {index} out of bounds in {name}"))?;
        let full = e.name();
        let display = short_name(&full, index);
        return Ok((display, e.data_vec()?));
    }
    if raw.starts_with(b"BHF3") || raw.starts_with(b"BHF4") {
        let body = sibling_bdt.context("split binder header requires its sibling .bdt file")?;
        let view = bnd::BinderView::parse_split(&raw, body)?;
        let e = view
            .entries
            .get(index)
            .with_context(|| format!("entry index {index} out of bounds in {name}"))?;
        let full = e.name();
        let display = short_name(&full, index);
        return Ok((display, e.data_vec()?));
    }
    if raw.starts_with(b"TPF\0") {
        let slices = tpf_slices(&raw)?;
        let (tex_name, dds) = slices
            .get(index)
            .with_context(|| format!("texture index {index} out of bounds in {name}"))?;
        let display = if tex_name.to_ascii_lowercase().ends_with(".dds") {
            tex_name.clone()
        } else {
            format!("{tex_name}.dds")
        };
        return Ok((display, dds.to_vec()));
    }
    bail!("cannot index into non-container {name}")
}

/// Decode a DDS (or single-texture TPF) for fast UI preview up to `max_side` px.
pub fn preview_dds(name: &str, data: &[u8], max_side: u32) -> Result<TexturePreview> {
    let raw = dcx::decompress_cow(data)?;
    let (tex_name, dds_owned): (String, Cow<'_, [u8]>) = if raw.starts_with(b"TPF\0") {
        let (n, dds) = veyveytool_textures::tpf_first(&raw)?
            .with_context(|| format!("TPF {name} contains no supported textures"))?;
        (n, Cow::Owned(dds))
    } else {
        (name.to_owned(), raw)
    };
    let info = dds_info(&dds_owned)?;
    let tex = decode_dds(&tex_name, &dds_owned, max_side)?;
    Ok(TexturePreview {
        name: tex.name,
        width: tex.width,
        height: tex.height,
        info,
        rgba: tex.rgba,
    })
}
