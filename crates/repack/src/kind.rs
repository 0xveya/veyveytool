//! File kind classification and per-file capability detection.
use serde::{Deserialize, Serialize};
use veyveytool_formats::dcx;

/// High-level asset category shown as filter switches in the UI and `--only` in CLI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    Textures,
    Scripts,
    Text,
    Params,
    Animations,
    Models,
    Maps,
    Other,
}

impl FileKind {
    /// Ordered kinds shown as switches (including `Other` last).
    pub const ALL: [Self; 8] = [
        Self::Textures,
        Self::Scripts,
        Self::Text,
        Self::Params,
        Self::Animations,
        Self::Models,
        Self::Maps,
        Self::Other,
    ];

    /// The seven named asset categories.
    pub const NAMED: [Self; 7] = [
        Self::Textures,
        Self::Scripts,
        Self::Text,
        Self::Params,
        Self::Animations,
        Self::Models,
        Self::Maps,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Textures => "Textures",
            Self::Scripts => "Scripts",
            Self::Text => "Text",
            Self::Params => "Params",
            Self::Animations => "Animations",
            Self::Models => "Models",
            Self::Maps => "Maps",
            Self::Other => "Other",
        }
    }

    /// Parse a CLI `--only` kind token (case-insensitive, singular or plural).
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "texture" | "textures" | "tex" | "tpf" | "dds" => Some(Self::Textures),
            "script" | "scripts" | "lua" | "esd" | "ai" => Some(Self::Scripts),
            "text" | "msg" | "fmg" | "messages" => Some(Self::Text),
            "param" | "params" | "regulation" => Some(Self::Params),
            "anim" | "anims" | "animation" | "animations" | "tae" | "hkx" => Some(Self::Animations),
            "model" | "models" | "flver" | "chr" | "parts" | "obj" => Some(Self::Models),
            "map" | "maps" | "msb" | "emevd" => Some(Self::Maps),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Strip a trailing `.dcx` extension (case-insensitive).
pub(crate) fn strip_dcx(name: &str) -> &str {
    if name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(".dcx") {
        &name[..name.len() - 4]
    } else {
        name
    }
}

/// Extract the lowercased file name (last component) without `.dcx`.
fn base_stem_ext(path: &str) -> (String, String) {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let plain = strip_dcx(base).to_ascii_lowercase();
    let ext = plain
        .rsplit_once('.')
        .map_or_else(String::new, |(_, e)| e.to_owned());
    (plain, ext)
}

/// Classify a game file path into a [`FileKind`].
pub fn classify_path(path: &str) -> FileKind {
    let (plain, ext) = base_stem_ext(path);
    if matches!(
        plain.as_str(),
        "regulation.bin" | "data0.bdt" | "enc_regulation.bnd"
    ) {
        return FileKind::Params;
    }
    // Files that were taken out and converted.
    for (end, kind) in [
        (".png", FileKind::Textures),
        (".fmg.json", FileKind::Text),
        (".param.csv", FileKind::Params),
        (".param.toml", FileKind::Params),
    ] {
        if plain.ends_with(end) {
            return kind;
        }
    }
    match ext.as_str() {
        "tpf" | "tpfbhd" | "tpfbdt" | "chrtpfbhd" | "chrtpfbdt" | "texbnd" | "dds" => {
            FileKind::Textures
        }
        "luabnd" | "lua" | "luac" | "hks" | "esd" | "talkesdbnd" | "esdbnd" | "luagnl"
        | "luainfo" => FileKind::Scripts,
        "msgbnd" | "fmg" => FileKind::Text,
        "parambnd" | "param" | "paramdefbnd" | "paramdef" | "gparam" | "fltparam" => {
            FileKind::Params
        }
        "anibnd" | "tae" | "hkx" | "hkxbhd" | "hkxbdt" => FileKind::Animations,
        "chrbnd" | "partsbnd" | "objbnd" | "flver" | "matbin" | "mtd" | "ffxbnd" | "fxr"
        | "remobnd" | "cutscenebnd" | "geomhkxbnd" => FileKind::Models,
        "msb" | "mapbnd" | "nvmbnd" | "btl" | "btab" | "mcg" | "mcp" | "emevd" | "emeld"
        | "nva" | "nvm" | "nvma" | "mapbhd" | "mapbdt" => FileKind::Maps,
        _ => FileKind::Other,
    }
}

/// Whether `path` looks like an expandable FromSoftware container by name.
pub fn is_container_name(path: &str) -> bool {
    let (plain, ext) = base_stem_ext(path);
    if matches!(plain.as_str(), "regulation.bin" | "data0.bdt") {
        return true;
    }
    ext.ends_with("bnd")
        || matches!(
            ext.as_str(),
            "tpf" | "tpfbhd" | "chrtpfbhd" | "hkxbhd" | "bhd"
        )
}

/// Concrete operations that actually work on a given file's bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub dcx: bool,
    pub binder: bool,
    pub tpf: bool,
    pub dds: bool,
    pub lua_decompile: bool,
    pub lua_source: bool,
    pub esd: bool,
    pub fmg: bool,
    pub param: bool,
}

impl Capabilities {
    pub fn any(self) -> bool {
        self.dcx
            || self.binder
            || self.tpf
            || self.dds
            || self.lua_decompile
            || self.lua_source
            || self.esd
            || self.fmg
            || self.param
    }
}

/// Return the DCX preset name (e.g. `"DCX_DFLT_10000_24_9"`, `"DCX_KRAK"`) if compressed.
pub fn dcx_preset_name(data: &[u8]) -> Option<String> {
    dcx::inspect(data).ok().flatten().map(|h| h.preset_name())
}

/// Inspect `data` (and its file name) to determine which conversions genuinely work.
pub fn inspect_capabilities(name: &str, data: &[u8]) -> Capabilities {
    let mut cap = Capabilities {
        dcx: dcx::is_compressed(data),
        ..Default::default()
    };
    let raw = match dcx::decompress_cow(data) {
        Ok(b) => b,
        Err(_) => return cap,
    };
    let (plain, ext) = base_stem_ext(name);
    if raw.starts_with(b"BND3")
        || raw.starts_with(b"BND4")
        || raw.starts_with(b"BHF3")
        || raw.starts_with(b"BHF4")
        || crate::browse::detect_regulation_layout(&plain, data).is_some()
    {
        cap.binder = true;
    } else if raw.starts_with(b"TPF\0") {
        cap.tpf = true;
    } else if raw.starts_with(b"DDS ") {
        cap.dds = true;
    } else if raw.starts_with(b"\x1bLua\x50") {
        cap.lua_decompile = true;
    } else if raw.starts_with(b"fSSL") || raw.starts_with(b"fsSL") {
        cap.esd = true;
    } else if ext == "fmg" && veyveytool_formats::fmg::Fmg::parse(&raw).is_ok() {
        cap.fmg = true;
    } else if ext == "param" && veyveytool_params::table::ParamTable::parse(&raw).is_ok() {
        cap.param = true;
    } else if matches!(ext.as_str(), "lua" | "hks")
        && !raw.starts_with(b"\x1bLua")
        && !raw.contains(&0)
    {
        cap.lua_source = true;
    }
    cap
}
