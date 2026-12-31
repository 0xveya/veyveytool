//! The app's own icon: the default, or an image chosen in Settings.
use super::*;

/// Image-target id that means "the app icon" rather than a workspace.
pub(super) const APP_ICON: u64 = u64::MAX;

pub(super) fn default_app_icon() -> std::sync::Arc<Image> {
    std::sync::Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../../assets/app-icon-64.png").to_vec(),
    ))
}

fn image_format(path: &std::path::Path) -> Option<ImageFormat> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => ImageFormat::Png,
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::Webp,
        "gif" => ImageFormat::Gif,
        "svg" => ImageFormat::Svg,
        "bmp" => ImageFormat::Bmp,
        _ => return None,
    })
}

/// A custom app icon previously chosen in Settings.
pub(super) fn stored_app_icon() -> Option<std::sync::Arc<Image>> {
    let dir = veyveytool_core::config::dir().ok()?.join("icons");
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        let name = path.file_stem()?.to_str()?;
        (name == "app-icon")
            .then(|| image_format(&path))
            .flatten()
            .and_then(|format| {
                Some(std::sync::Arc::new(Image::from_bytes(
                    format,
                    std::fs::read(&path).ok()?,
                )))
            })
    })
}

/// Copy `source` into the config directory as the app icon and load it.
pub(super) fn load_app_icon(
    source: &std::path::Path,
) -> anyhow::Result<(std::sync::Arc<Image>, std::path::PathBuf)> {
    let format = image_format(source)
        .ok_or_else(|| anyhow::anyhow!("Use a PNG, JPG, WebP, GIF, SVG or BMP image"))?;
    let bytes = std::fs::read(source)?;
    let dir = veyveytool_core::config::dir()?.join("icons");
    std::fs::create_dir_all(&dir)?;
    let stored = replace_app_icon(&dir, format.extension(), &bytes)?;
    Ok((
        std::sync::Arc::new(Image::from_bytes(format, bytes)),
        stored,
    ))
}

/// Makes `bytes` the only app icon in `dir`. They may come from the icon that's
/// already there.
fn replace_app_icon(
    dir: &std::path::Path,
    extension: &str,
    bytes: &[u8],
) -> std::io::Result<std::path::PathBuf> {
    for entry in std::fs::read_dir(dir)?.flatten() {
        if entry.file_name().to_string_lossy().starts_with("app-icon.") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let stored = dir.join(format!("app-icon.{extension}"));
    std::fs::write(&stored, bytes)?;
    Ok(stored)
}

/// Gives launchers the same icon as the app, where setup or `mise run
/// install:desktop` made a menu entry, and says what became of it.
pub(super) fn install_desktop_icon(path: &std::path::Path) -> anyhow::Result<&'static str> {
    if cfg!(windows) {
        return Ok("");
    }
    let data = veyveytool_folders::data_dir()
        .ok_or_else(|| anyhow::anyhow!("Can't find your data folder"))?;
    replace_launcher_icon(&data, path)
}

fn replace_launcher_icon(
    data: &std::path::Path,
    path: &std::path::Path,
) -> anyhow::Result<&'static str> {
    if !data.join("applications/veyveytool.desktop").is_file() {
        return Ok("; launchers keep theirs");
    }
    let target = match image_format(path) {
        Some(ImageFormat::Png) => "icons/hicolor/256x256/apps/veyveytool.png",
        Some(ImageFormat::Svg) => "icons/hicolor/scalable/apps/veyveytool.svg",
        _ => return Ok("; launchers keep theirs (use a PNG or SVG for those)"),
    };
    let target = data.join(target);
    std::fs::create_dir_all(target.parent().expect("it's in a folder"))?;
    std::fs::copy(path, &target)
        .map_err(|error| anyhow::anyhow!("{}: {error}", target.display()))?;
    Ok("; launchers update after their icon cache refreshes")
}

#[cfg(test)]
mod tests {
    use super::{replace_app_icon, replace_launcher_icon};

    #[test]
    fn launchers_get_the_icon_only_where_veyveytool_is_in_the_menu() {
        let dir = tempfile::tempdir().unwrap();
        let (data, icon) = (dir.path().join("data"), dir.path().join("app-icon.png"));
        std::fs::write(&icon, "new").unwrap();
        let shown = data.join("icons/hicolor/256x256/apps/veyveytool.png");
        assert!(replace_launcher_icon(&data, &icon).is_ok());
        assert!(!shown.exists());
        std::fs::create_dir_all(data.join("applications")).unwrap();
        std::fs::write(data.join("applications/veyveytool.desktop"), "").unwrap();
        replace_launcher_icon(&data, &icon).unwrap();
        assert_eq!(std::fs::read(&shown).unwrap(), b"new");
        std::fs::remove_file(&shown).unwrap();
        std::fs::create_dir(&shown).unwrap();
        assert!(replace_launcher_icon(&data, &icon).is_err());
    }

    #[test]
    fn a_new_icon_replaces_the_old_one_even_if_it_is_the_same_file() {
        let dir = std::env::temp_dir().join(format!("vt-app-icon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = || -> Vec<_> {
            let entries = std::fs::read_dir(&dir).unwrap().flatten();
            entries.map(|entry| entry.path()).collect()
        };
        let first = replace_app_icon(&dir, "gif", b"one").unwrap();
        assert_eq!(files(), [first]);
        for _ in 0..2 {
            let stored = replace_app_icon(&dir, "png", b"two").unwrap();
            assert_eq!(std::fs::read(&stored).unwrap(), b"two");
            assert_eq!(files(), [stored]);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
