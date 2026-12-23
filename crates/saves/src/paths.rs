//! Paths as people read and write them.
use std::path::{Path, PathBuf};

/// A path as typed or pasted: maybe quoted, maybe from the home folder.
pub fn typed(text: &str) -> PathBuf {
    let text = text.trim();
    let text = (text.strip_prefix("file://").unwrap_or(text)).trim_matches(['"', '\'']);
    match (text.strip_prefix('~'), dirs::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => text.into(),
    }
}

/// A path that fits a row: its end says which folder it is.
pub fn short(path: &Path) -> String {
    const LONGEST: usize = 58;
    let home = dirs::home_dir().and_then(|home| Some(path.strip_prefix(home).ok()?.to_owned()));
    let text = match home {
        Some(rest) if !rest.as_os_str().is_empty() => {
            format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
        }
        _ => path.display().to_string(),
    };
    let length = text.chars().count();
    if length <= LONGEST {
        return text;
    }
    let end: String = text.chars().skip(length - LONGEST + 1).collect();
    // Whole folders, unless the last one is that long itself.
    let start = end.find(std::path::is_separator).unwrap_or(0);
    format!("…{}", &end[start..])
}

#[cfg(test)]
mod tests {
    use super::{short, typed};
    use std::path::Path;

    #[test]
    fn long_paths_keep_their_end() {
        let brief = "/games/save.sl2";
        assert_eq!(short(Path::new(brief)), brief);
        let long = "/mnt/data/SteamLibrary/steamapps/compatdata/374320/pfx/drive_c/76561198000000000/DS30000.sl2";
        let shown = short(Path::new(long));
        assert_eq!(shown, "…/374320/pfx/drive_c/76561198000000000/DS30000.sl2");
        let name = "ü".repeat(90);
        assert_eq!(short(Path::new(&name)).chars().count(), 58);
    }

    #[test]
    fn typeds_may_be_quoted_or_from_home() {
        assert_eq!(typed(" '/a b/c' "), Path::new("/a b/c"));
        assert_eq!(typed("file:///a/b"), Path::new("/a/b"));
        assert_eq!(typed("~/x"), dirs::home_dir().unwrap().join("x"));
        assert_eq!(typed("~x"), Path::new("~x"));
    }
}
