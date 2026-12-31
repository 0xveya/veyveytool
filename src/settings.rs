//! Every file of settings, with those of the parts that only the app has.
#[cfg(feature = "inspector")]
use veyveytool_core::settings::Group;
use veyveytool_core::settings::{ALL, Part};

#[cfg(feature = "inspector")]
pub const INSTALLATIONS: Part =
    Part::of::<veyveytool_inspector::InstallationConfig>("installations.toml", Group::Games);
/// Kept in the database, so that it has a name only in Lua.
#[cfg(feature = "inspector")]
pub const BOSSES: Part = Part::without_file::<crate::app::FightsShown>("bosses", Group::Bosses)
    .exported(crate::app::FightsShown::to_export);
#[cfg(feature = "viewer3d")]
pub const MAP3D: Part = Part::of::<crate::app::MapNavigation>("map3d.toml", Group::Bosses);
#[cfg(feature = "viewer3d")]
pub const VIEWER: Part =
    Part::of::<veyveytool_inspector::model::ViewerSettings>("viewer.toml", Group::Bosses);

/// All of them, for what can be set in Lua.
pub fn parts() -> Vec<Part> {
    let mut parts = ALL.to_vec();
    parts.push(veyveytool_core::themes::PART);
    parts.push(veyveytool_core::custom::written::PART);
    #[cfg(feature = "inspector")]
    parts.extend([INSTALLATIONS, BOSSES]);
    #[cfg(feature = "viewer3d")]
    parts.extend([MAP3D, VIEWER]);
    parts
}

/// Those for a file that may be passed on. Where games are and how big a window
/// was is only of use here.
#[cfg(feature = "lua")]
pub fn to_export() -> Vec<Part> {
    let mut parts = parts();
    parts.retain(|part| !matches!(part.name(), "installations" | "darksouls1-window"));
    parts
}

#[cfg(all(test, feature = "viewer3d"))]
mod tests {
    use super::parts;
    use std::{fs, path::Path};

    /// Files that aren't settings, or that a file from somebody else has no
    /// business in.
    const NOT_IN_LUA: &[(&str, &str)] = &[
        ("hits-sending.toml", "it says where data is sent"),
        (
            "darksouls1-skin-originals.toml",
            "it's what the app found in a game",
        ),
        ("darksouls1-presets.toml", "these are lists of your own"),
        ("darksouls2-presets.toml", "these are lists of your own"),
        ("darksouls3-presets.toml", "these are lists of your own"),
        ("elden-ring-presets.toml", "these are lists of your own"),
        ("config.toml", "it's bawa's"),
    ];

    fn sources(folder: &Path, found: &mut Vec<String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|ending| ending == "rs")
                && !path.ends_with("stored_tests.rs")
            {
                let text = fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap_or_default();
                let ends = code.match_indices(".toml\"").map(|(at, _)| &code[..at]);
                let names = ends.filter_map(|before| Some(before.rsplit_once('"')?.1));
                let is_part = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
                let names = names.filter(|name| !name.is_empty() && name.chars().all(is_part));
                found.extend(names.map(|name| format!("{name}.toml")));
            }
        }
    }

    #[test]
    fn every_settings_file_can_be_set_in_lua() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = Vec::new();
        for folder in ["src", "crates/core/src"] {
            sources(&root.join(folder), &mut found);
        }
        assert!(found.iter().any(|file| file == "hits.toml"));
        let parts = parts();
        for file in found {
            let is_known = parts.iter().any(|part| part.file == file)
                || NOT_IN_LUA.iter().any(|(other, _)| *other == file);
            assert!(is_known, "{file} is missing in `settings::parts`");
        }
    }
}
