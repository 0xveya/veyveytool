//! Unpack/repack manifests: native `_veyvey-manifest.json` plus read-only
//! compatibility with Yabber (`_yabber-*.xml`) and WitchyBND (`_witchy-*.xml`)
//! manifests (both GPL-3.0, own parser via `roxmltree`).
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use veyveytool_formats::bnd::{BinderKind, BinderMeta};
use veyveytool_formats::dcx::{DcxHeader, DcxKind};
use veyveytool_textures::FloatStruct;

pub const NATIVE_MANIFEST: &str = "_veyvey-manifest.json";

/// Exact DCX compression metadata stored in a manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DcxMeta {
    pub preset: String,
    pub kind: String,
    pub unk04: u32,
    pub unk10: u32,
    pub unk14: u32,
    pub dcp_params: [u8; 20],
    #[serde(default)]
    pub is_dcp: bool,
}

impl From<&DcxHeader> for DcxMeta {
    fn from(h: &DcxHeader) -> Self {
        Self {
            preset: h.preset_name(),
            kind: String::from_utf8_lossy(h.kind.as_tag()).into_owned(),
            unk04: h.unk04,
            unk10: h.unk10,
            unk14: h.unk14,
            dcp_params: h.dcp_params,
            is_dcp: h.is_dcp,
        }
    }
}

impl DcxMeta {
    pub fn to_header(&self) -> Result<DcxHeader> {
        let tag: [u8; 4] = self
            .kind
            .as_bytes()
            .try_into()
            .ok()
            .context("invalid DCX kind tag")?;
        let kind =
            DcxKind::from_tag(&tag).with_context(|| format!("unknown DCX kind {:?}", self.kind))?;
        Ok(DcxHeader {
            kind,
            unk04: self.unk04,
            unk10: self.unk10,
            unk14: self.unk14,
            dcp_params: self.dcp_params,
            is_dcp: self.is_dcp,
        })
    }
}

fn default_alignment() -> usize {
    16
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

/// Binder header fields stored in a manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinderMetaJson {
    pub kind: String,
    pub version: String,
    pub raw_format: u8,
    pub big_endian: bool,
    pub bit_big_endian: bool,
    #[serde(default)]
    pub unicode: bool,
    #[serde(default)]
    pub flag1: bool,
    #[serde(default)]
    pub flag2: bool,
    #[serde(default)]
    pub extended: u8,
    #[serde(default)]
    pub unk0f: u8,
    #[serde(default)]
    pub unk18: i32,
    #[serde(default = "default_alignment")]
    pub data_alignment: usize,
}

impl From<&BinderMeta> for BinderMetaJson {
    fn from(m: &BinderMeta) -> Self {
        let kind = match m.kind {
            BinderKind::Bnd3 => "bnd3",
            BinderKind::Bnd4 => "bnd4",
            BinderKind::Bxf3 => "bxf3",
            BinderKind::Bxf4 => "bxf4",
        };
        Self {
            kind: kind.to_owned(),
            version: m.version.clone(),
            raw_format: m.raw_format,
            big_endian: m.big_endian,
            bit_big_endian: m.bit_big_endian,
            unicode: m.unicode,
            flag1: m.flag1,
            flag2: m.flag2,
            extended: m.extended,
            unk0f: m.unk0f,
            unk18: m.unk18,
            data_alignment: m.data_alignment,
        }
    }
}

impl BinderMetaJson {
    pub fn to_meta(&self) -> Result<BinderMeta> {
        let kind = match self.kind.as_str() {
            "bnd3" => BinderKind::Bnd3,
            "bnd4" => BinderKind::Bnd4,
            "bxf3" => BinderKind::Bxf3,
            "bxf4" => BinderKind::Bxf4,
            other => bail!("unknown binder kind {other:?}"),
        };
        Ok(BinderMeta {
            kind,
            version: self.version.clone(),
            raw_format: self.raw_format,
            big_endian: self.big_endian,
            bit_big_endian: self.bit_big_endian,
            unicode: self.unicode,
            flag1: self.flag1,
            flag2: self.flag2,
            extended: self.extended,
            unk0f: self.unk0f,
            unk18: self.unk18,
            data_alignment: self.data_alignment.max(16),
        })
    }
}

/// Folder inside an unpacked folder with the files that were converted.
pub const ORIGINALS: &str = "_veyvey-original";

/// The file a converted one was made from. Pictures and scripts can't be turned
/// back into the same bytes, so an unedited one is packed from this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Original {
    pub path: String,
    /// SHA-256 of the converted file as it was written.
    pub converted: String,
}

/// SHA-256 of `data` in hex.
pub(crate) fn digest(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    Sha256::digest(data)
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// A path a manifest names, only inside `dir`: manifests come with folders of
/// other people.
pub(crate) fn inside(dir: &Path, name: &str) -> Result<PathBuf> {
    let name = name.replace('\\', "/");
    ensure!(
        !name.is_empty()
            && !name.contains(':')
            && Path::new(&name)
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "{name:?} leads out of the folder"
    );
    Ok(dir.join(name))
}

/// One entry inside a binder manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinderEntryJson {
    pub id: i32,
    pub flags: u8,
    /// Exact original binder path (including drive/root if present).
    pub name: String,
    /// Relative path inside the unpacked directory (may point to a nested folder or converted file).
    pub disk_path: String,
    /// Inner per-entry DCX compression header when `flags & 1 != 0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner_dcx: Option<DcxMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<Original>,
}

/// Optional TPF float struct serialized in JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloatStructJson {
    pub unk00: i32,
    pub values: Vec<f32>,
}

impl From<&FloatStruct> for FloatStructJson {
    fn from(fs: &FloatStruct) -> Self {
        Self {
            unk00: fs.unk00,
            values: fs.values.clone(),
        }
    }
}

impl From<&FloatStructJson> for FloatStruct {
    fn from(fs: &FloatStructJson) -> Self {
        Self {
            unk00: fs.unk00,
            values: fs.values.clone(),
        }
    }
}

/// One texture entry inside a TPF manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TpfEntryJson {
    pub name: String,
    pub disk_path: String,
    pub format: u8,
    pub tex_type: u8,
    /// Original TPF header mipmap count (`None` for Yabber/WitchyBND XMLs,
    /// which omit it and infer from the DDS header on repack).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mipmaps: Option<u8>,
    pub flags1: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub float_struct: Option<FloatStructJson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<Original>,
}

/// Container manifest written when opening and read when repacking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Manifest {
    Binder {
        filename: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bdt_filename: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dcx: Option<DcxMeta>,
        meta: BinderMetaJson,
        entries: Vec<BinderEntryJson>,
    },
    Regulation {
        filename: String,
        layout: String,
        iv_hex: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dcx: Option<DcxMeta>,
        meta: BinderMetaJson,
        entries: Vec<BinderEntryJson>,
    },
    Tpf {
        filename: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dcx: Option<DcxMeta>,
        platform: u8,
        flag2: u8,
        encoding: u8,
        #[serde(default, skip_serializing_if = "is_zero_usize")]
        pre_data_pad: usize,
        textures: Vec<TpfEntryJson>,
    },
    Dcx {
        filename: String,
        dcx: DcxMeta,
        inner_filename: String,
    },
}

const FOREIGN_MANIFESTS: &[&str] = &[
    "_yabber-bnd3.xml",
    "_yabber-bnd4.xml",
    "_yabber-bxf3.xml",
    "_yabber-bxf4.xml",
    "_yabber-tpf.xml",
    "_yabber-dcx.xml",
    "_witchy-bnd3.xml",
    "_witchy-bnd4.xml",
    "_witchy-bxf3.xml",
    "_witchy-bxf4.xml",
    "_witchy-tpf.xml",
    "_witchy-dcx.xml",
];

/// Locate `_veyvey-manifest.json` or a Yabber/WitchyBND XML manifest in `dir`.
pub fn find_manifest(dir: &Path) -> Option<PathBuf> {
    let native = dir.join(NATIVE_MANIFEST);
    if native.is_file() {
        return Some(native);
    }
    for name in FOREIGN_MANIFESTS {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Whether `path` can be repacked directly (manifest folder or `.fmg.json` / `.param.csv` / `.param.toml`).
pub fn is_packable_path(path: &Path) -> bool {
    if path.is_dir() {
        return find_manifest(path).is_some();
    }
    if path.is_file() {
        let lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        return lower.ends_with(".fmg.json")
            || lower.ends_with(".param.csv")
            || lower.ends_with(".param.toml");
    }
    false
}

/// Read a native JSON manifest or a Yabber/WitchyBND XML manifest from `dir`.
pub fn read_manifest(dir: &Path) -> Result<Manifest> {
    let path =
        find_manifest(dir).with_context(|| format!("no manifest found in {}", dir.display()))?;
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("read manifest {}", path.display()))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if name == NATIVE_MANIFEST {
        return serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()));
    }
    parse_foreign_xml(&text, name).with_context(|| format!("parse {}", path.display()))
}

fn child_text<'a>(node: roxmltree::Node<'a, 'a>, tag: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(tag))
        .and_then(|n| n.text())
        .map(str::trim)
}

fn parse_u8_auto(s: &str) -> Result<u8> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Ok(u8::from_str_radix(hex, 16)?)
    } else if let Ok(v) = s.parse::<u8>() {
        Ok(v)
    } else {
        Ok(u8::from_str_radix(s, 16)?)
    }
}

fn parse_bool(s: Option<&str>, default: bool) -> bool {
    match s {
        Some(v) => v.eq_ignore_ascii_case("true") || v == "1",
        None => default,
    }
}

fn parse_xml_dcx(root: roxmltree::Node<'_, '_>) -> Result<Option<DcxMeta>> {
    let Some(comp) = child_text(root, "compression") else {
        return Ok(None);
    };
    let Some(mut hdr) = DcxHeader::from_name(comp)? else {
        return Ok(None);
    };
    if let Some(lvl) = child_text(root, "compressionLevel").and_then(|s| s.parse::<u8>().ok()) {
        hdr.dcp_params[0] = lvl;
    }
    Ok(Some(DcxMeta::from(&hdr)))
}

fn parse_foreign_xml(xml: &str, manifest_name: &str) -> Result<Manifest> {
    let cleaned = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let doc = roxmltree::Document::parse(cleaned)?;
    let root = doc.root_element();
    let tag = root.tag_name().name().to_ascii_lowercase();
    match tag.as_str() {
        "bnd3" | "bnd4" | "bxf3" | "bxf4" => parse_foreign_binder(root, &tag),
        "tpf" => parse_foreign_tpf(root),
        "dcx" => {
            let filename = child_text(root, "filename")
                .context("missing <filename>")?
                .to_owned();
            let dcx = parse_xml_dcx(root)?.context("missing <compression> in DCX manifest")?;
            let inner_filename = crate::kind::strip_dcx(&filename).to_owned();
            Ok(Manifest::Dcx {
                filename,
                dcx,
                inner_filename,
            })
        }
        _ => bail!("unsupported XML manifest root <{tag}> in {manifest_name}"),
    }
}

fn parse_i32_auto(s: &str) -> Result<i32> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Ok(u32::from_str_radix(hex, 16)? as i32)
    } else {
        Ok(s.parse::<i32>()?)
    }
}

fn parse_binder_format(s: &str, bit_big_endian: bool) -> Result<u8> {
    let s = s.trim();
    if s.starts_with("0x") || s.starts_with("0X") || s.chars().all(|c| c.is_ascii_digit()) {
        return parse_u8_auto(s);
    }
    let mut logical = 0u8;
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "none" => {}
            "bigendian" => logical |= 0x01,
            "ids" => logical |= 0x02,
            "names1" => logical |= 0x04,
            "names2" => logical |= 0x08,
            "longoffsets" => logical |= 0x10,
            "compression" => logical |= 0x20,
            "flag6" => logical |= 0x40,
            "flag7" => logical |= 0x80,
            _ => return parse_u8_auto(s),
        }
    }
    Ok(BinderMeta::encode_format(logical, bit_big_endian))
}

fn parse_entry_flags(s: &str, bit_big_endian: bool) -> Result<u8> {
    let s = s.trim();
    if s.starts_with("0x") || s.starts_with("0X") || s.chars().all(|c| c.is_ascii_digit()) {
        let raw = parse_u8_auto(s)?;
        return Ok(if bit_big_endian {
            raw
        } else {
            raw.reverse_bits()
        });
    }
    let mut logical = 0u8;
    for part in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "none" => {}
            "compressed" => logical |= 0x01,
            "flag1" => logical |= 0x02,
            "flag2" => logical |= 0x04,
            "flag3" => logical |= 0x08,
            "flag4" => logical |= 0x10,
            "flag5" => logical |= 0x20,
            "flag6" => logical |= 0x40,
            "flag7" => logical |= 0x80,
            _ => {
                let raw = parse_u8_auto(s)?;
                return Ok(if bit_big_endian {
                    raw
                } else {
                    raw.reverse_bits()
                });
            }
        }
    }
    Ok(logical)
}

fn child_node<'a>(node: roxmltree::Node<'a, 'a>, tag: &str) -> Option<roxmltree::Node<'a, 'a>> {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(tag))
}

fn parse_foreign_binder(root: roxmltree::Node<'_, '_>, tag: &str) -> Result<Manifest> {
    let is_split = matches!(tag, "bxf3" | "bxf4");
    let bhd_node = child_node(root, "bhd");
    let bdt_node = child_node(root, "bdt");
    let filename = child_text(root, "bhd_filename")
        .or_else(|| bhd_node.and_then(|n| child_text(n, "filename")))
        .or_else(|| child_text(root, "filename"))
        .context("missing <filename>")?
        .to_owned();
    let bdt_filename = if is_split {
        Some(
            child_text(root, "bdt_filename")
                .or_else(|| bdt_node.and_then(|n| child_text(n, "filename")))
                .map(str::to_owned)
                .unwrap_or_else(|| sibling_bdt_name(&filename)),
        )
    } else {
        None
    };
    let dcx = parse_xml_dcx(root)?;
    let version = child_text(root, "timestamp")
        .or_else(|| child_text(root, "version"))
        .or_else(|| bhd_node.and_then(|n| child_text(n, "timestamp")))
        .or_else(|| bhd_node.and_then(|n| child_text(n, "version")))
        .unwrap_or("07D7R6")
        .to_owned();
    let big_endian = parse_bool(
        child_text(root, "bigendian").or_else(|| bhd_node.and_then(|n| child_text(n, "bigendian"))),
        false,
    );
    let bit_big_endian = parse_bool(
        child_text(root, "bitbigendian")
            .or_else(|| child_text(root, "unk1"))
            .or_else(|| bhd_node.and_then(|n| child_text(n, "bitbigendian"))),
        false,
    );
    let raw_format = child_text(root, "format")
        .or_else(|| bhd_node.and_then(|n| child_text(n, "format")))
        .map(|s| parse_binder_format(s, bit_big_endian))
        .transpose()?
        .unwrap_or(0x74);
    let unicode = parse_bool(
        child_text(root, "unicode").or_else(|| bhd_node.and_then(|n| child_text(n, "unicode"))),
        tag.ends_with('4'),
    );
    let flag1 = parse_bool(
        child_text(root, "flag1").or_else(|| bhd_node.and_then(|n| child_text(n, "flag1"))),
        false,
    );
    let flag2 = parse_bool(
        child_text(root, "flag2").or_else(|| bhd_node.and_then(|n| child_text(n, "flag2"))),
        false,
    );
    let extended = child_text(root, "extended")
        .or_else(|| bhd_node.and_then(|n| child_text(n, "extended")))
        .map(parse_u8_auto)
        .transpose()?
        .unwrap_or(if tag == "bnd4" { 4 } else { 0 });
    let unk0f = child_text(root, "unk0f")
        .map(parse_u8_auto)
        .transpose()?
        .unwrap_or(0);
    let unk18 = child_text(root, "unk18")
        .or_else(|| child_text(root, "unk2"))
        .map(parse_i32_auto)
        .transpose()?
        .unwrap_or(0);
    let binder_root = child_text(root, "root").unwrap_or("");

    let mut entries = Vec::new();
    if let Some(files_node) = child_node(root, "files") {
        for file_node in files_node
            .children()
            .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("file"))
        {
            let flags = child_text(file_node, "flags")
                .map(|s| parse_entry_flags(s, bit_big_endian))
                .transpose()?
                .unwrap_or(0x02);
            let id = child_text(file_node, "id")
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(-1);
            let file_root = child_text(file_node, "root").unwrap_or("");
            let rel_path = child_text(file_node, "path").unwrap_or("");
            let full_name = if !file_root.is_empty() {
                format!("{file_root}{rel_path}")
            } else if !binder_root.is_empty() {
                let sep = if binder_root.ends_with(['\\', '/']) || rel_path.starts_with(['\\', '/'])
                {
                    ""
                } else {
                    "\\"
                };
                format!("{binder_root}{sep}{rel_path}")
            } else {
                rel_path.to_owned()
            };
            let disk_path = rel_path.trim_start_matches(['\\', '/']).replace('\\', "/");
            let inner_dcx = parse_xml_dcx(file_node)?;
            entries.push(BinderEntryJson {
                id,
                flags,
                name: full_name,
                disk_path,
                inner_dcx,
                original: None,
            });
        }
    }

    Ok(Manifest::Binder {
        filename,
        bdt_filename,
        dcx,
        meta: BinderMetaJson {
            kind: tag.to_owned(),
            version,
            raw_format,
            big_endian,
            bit_big_endian,
            unicode,
            flag1,
            flag2,
            extended,
            unk0f,
            unk18,
            data_alignment: 16,
        },
        entries,
    })
}

fn parse_foreign_tpf(root: roxmltree::Node<'_, '_>) -> Result<Manifest> {
    let filename = child_text(root, "filename")
        .context("missing <filename>")?
        .to_owned();
    let dcx = parse_xml_dcx(root)?;
    let encoding = child_text(root, "encoding")
        .map(parse_u8_auto)
        .transpose()?
        .unwrap_or(1);
    let flag2 = child_text(root, "flag2")
        .map(parse_u8_auto)
        .transpose()?
        .unwrap_or(3);
    let mut textures = Vec::new();
    if let Some(list) = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("textures"))
    {
        for tex in list
            .children()
            .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("texture"))
        {
            let disk_name = child_text(tex, "name")
                .context("TPF texture missing <name>")?
                .to_owned();
            let stem = disk_name
                .strip_suffix(".dds")
                .or_else(|| disk_name.strip_suffix(".DDS"))
                .unwrap_or(&disk_name)
                .to_owned();
            let format = child_text(tex, "format")
                .map(parse_u8_auto)
                .transpose()?
                .unwrap_or(0);
            let flags1 = child_text(tex, "flags1")
                .map(parse_u8_auto)
                .transpose()?
                .unwrap_or(0);
            let float_struct = tex
                .children()
                .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("floatStruct"))
                .map(|fs| {
                    let unk00 = fs
                        .attribute("Unk00")
                        .and_then(|v| v.parse::<i32>().ok())
                        .unwrap_or(0);
                    let values = fs
                        .children()
                        .filter(|n| n.is_element())
                        .filter_map(|v| v.text()?.trim().parse::<f32>().ok())
                        .collect();
                    FloatStructJson { unk00, values }
                });
            textures.push(TpfEntryJson {
                name: stem,
                disk_path: disk_name,
                format,
                tex_type: 0,
                mipmaps: None, // filled from DDS header when repacking
                flags1,
                float_struct,
                original: None,
            });
        }
    }
    Ok(Manifest::Tpf {
        filename,
        dcx,
        platform: 0,
        flag2,
        encoding,
        pre_data_pad: 0,
        textures,
    })
}

pub(crate) fn sibling_bdt_name(bhd_name: &str) -> String {
    let lower = bhd_name.to_ascii_lowercase();
    if lower.ends_with("bhd") {
        let mut out = bhd_name[..bhd_name.len() - 3].to_owned();
        out.push_str("bdt");
        out
    } else if lower.ends_with("bhd.dcx") {
        let mut out = bhd_name[..bhd_name.len() - 7].to_owned();
        out.push_str("bdt.dcx");
        out
    } else {
        format!("{bhd_name}.bdt")
    }
}
