//! Pictures of the mouse cursor, for desktops that leave them to the program.
//! They are files of a theme, which may leave some to another theme.
use std::path::PathBuf;

#[derive(Debug)]
pub(super) struct Picture {
    pub width: usize,
    pub height: usize,
    /// The pixel that points at something.
    pub hot: [u32; 2],
    /// Red, green and blue are multiplied with alpha.
    pub pixels: Vec<u32>,
}

/// How large the arrow and the hand should be, before the scale.
pub(super) fn size() -> Option<u32> {
    let size = set("XCURSOR_SIZE")?.parse().ok();
    size.filter(|size| *size > 0)
}

/// The arrow and the hand from the theme in the environment or else `theme`.
pub(super) fn load(theme: &str, size: u32) -> [Option<Picture>; 2] {
    let theme = set("XCURSOR_THEME").unwrap_or_else(|| theme.into());
    let folders = folders();
    let load = |names: &[&str]| {
        let mut names = names.iter();
        names.find_map(|name| {
            let file = std::fs::read(find(&folders, &theme, name)?).ok()?;
            picture(&file, size)
        })
    };
    let hand = load(&["pointer", "hand", "hand2", "left_ptr"]);
    [load(&["left_ptr"]), hand]
}

fn set(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Where themes are, in the order of libXcursor.
fn folders() -> Vec<PathBuf> {
    let home = PathBuf::from(set("HOME").unwrap_or_default());
    let at_home = |path: &str| match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(path),
    };
    if let Some(path) = set("XCURSOR_PATH") {
        return path.split(':').map(at_home).collect();
    }
    let data = set("XDG_DATA_HOME").map(|path| at_home(&path).join("icons"));
    let mut folders = vec![
        data.unwrap_or_else(|| home.join(".local/share/icons")),
        home.join(".icons"),
    ];
    let shared = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    folders.extend(shared.split(':').map(|path| at_home(path).join("icons")));
    folders.push("/usr/share/pixmaps".into());
    folders
}

fn find(folders: &[PathBuf], theme: &str, name: &str) -> Option<PathBuf> {
    let mut themes = vec![theme.to_owned()];
    let mut at = 0;
    while let Some(theme) = themes.get(at).cloned() {
        at += 1;
        for folder in folders {
            let folder = folder.join(&theme);
            let file = folder.join("cursors").join(name);
            if file.is_file() {
                return Some(file);
            }
            let index = std::fs::read_to_string(folder.join("index.theme"));
            for parent in inherits(&index.unwrap_or_default()) {
                if !themes.iter().any(|known| known == parent) {
                    themes.push(parent.to_owned());
                }
            }
        }
        if at == themes.len() && !themes.iter().any(|known| known == "default") {
            themes.push("default".into());
        }
    }
    None
}

fn inherits(index: &str) -> impl Iterator<Item = &str> {
    let mut lines = index.lines();
    let line = lines.find_map(|line| {
        line.trim()
            .strip_prefix("Inherits")?
            .trim()
            .strip_prefix('=')
    });
    let names = line.unwrap_or_default().split([',', ';']);
    names.map(str::trim).filter(|name| !name.is_empty())
}

/// Reads the picture of about this size from a file of libXcursor.
fn picture(file: &[u8], size: u32) -> Option<Picture> {
    const PICTURE: u32 = 0xfffd_0002;
    let word = |at: usize| {
        let bytes = file.get(at..at + 4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    if !file.starts_with(b"Xcur") {
        return None;
    }
    let (start, count) = (word(4)? as usize, word(12)?.min(1000) as usize);
    // Each has its kind, its size and where it is. The first of a size begins
    // the animation, if it has one.
    let entries = (0..count).filter_map(|index| {
        let at = start + index * 12;
        (word(at)? == PICTURE).then_some((word(at + 4)?, word(at + 8)? as usize))
    });
    let (_, at) = entries.min_by_key(|(nominal, _)| nominal.abs_diff(size))?;
    let (width, height) = (word(at + 16)? as usize, word(at + 20)? as usize);
    if width == 0 || height == 0 || width > 0x7fff || height > 0x7fff {
        return None;
    }
    let pixels = (0..width * height).map(|index| word(at + 36 + index * 4));
    Some(Picture {
        width,
        height,
        hot: [word(at + 24)?, word(at + 28)?],
        pixels: pixels.collect::<Option<_>>()?,
    })
}

#[cfg(test)]
mod tests {
    use super::{find, inherits, picture};

    fn file(sizes: &[u32]) -> Vec<u8> {
        let mut words = vec![16, 0x1_0000, sizes.len() as u32];
        let start = 16 + sizes.len() * 12;
        for (index, size) in sizes.iter().enumerate() {
            words.extend([0xfffd_0002, *size, (start + index * 40) as u32]);
        }
        for size in sizes {
            words.extend([36, 0xfffd_0002, *size, 1, 1, 1, 1, 0, 0, *size]);
        }
        let words = words.iter().flat_map(|word| word.to_le_bytes());
        b"Xcur".iter().copied().chain(words).collect()
    }

    #[test]
    fn the_nearest_size_is_taken() {
        let file = file(&[16, 24, 48]);
        assert_eq!(picture(&file, 30).unwrap().pixels, [24]);
        assert_eq!(picture(&file, 96).unwrap().pixels, [48]);
        assert_eq!(picture(&file, 24).unwrap().hot, [1, 0]);
        assert!(picture(&file[..60], 24).is_none());
    }

    #[test]
    fn a_theme_may_leave_a_cursor_to_another() {
        let folder = std::env::temp_dir().join(format!("cursors-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("own")).unwrap();
        std::fs::create_dir_all(folder.join("base/cursors")).unwrap();
        let index = "[Icon Theme]\nName=Own\nInherits = missing, base\n";
        assert!(inherits(index).eq(["missing", "base"]));
        std::fs::write(folder.join("own/index.theme"), index).unwrap();
        std::fs::write(folder.join("base/cursors/pointer"), "").unwrap();
        let folders = [folder.clone()];
        let found = find(&folders, "own", "pointer");
        let missing = find(&folders, "own", "text");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, Some(folder.join("base/cursors/pointer")));
        assert_eq!(missing, None);
    }
}
