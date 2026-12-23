//! What Windows' list of installed apps shows, as registry values.
use crate::Layout;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Number(u32),
}

/// Our own value next to Windows': the desktop shortcut, if setup made one.
pub const DESKTOP_SHORTCUT: &str = "DesktopShortcut";

/// The values under [`UNINSTALL_KEY`](veyveytool_update::UNINSTALL_KEY).
/// `size` is in bytes.
pub fn values(layout: &Layout, version: &str, size: u64) -> Vec<(&'static str, Value)> {
    let text = |path: &Path| Value::Text(path.display().to_string());
    let uninstall = |arguments: &str| {
        let setup = layout.setup.as_deref().unwrap_or(&layout.executable);
        Value::Text(format!("\"{}\" {arguments}", setup.display()))
    };
    vec![
        ("DisplayName", Value::Text("veyveytool".into())),
        ("DisplayVersion", Value::Text(version.into())),
        ("DisplayIcon", text(&layout.icon)),
        ("Publisher", Value::Text("0xveya".into())),
        (
            "URLInfoAbout",
            Value::Text(format!("https://github.com/{}", crate::REPOSITORY)),
        ),
        ("InstallLocation", text(layout.folder())),
        ("UninstallString", uninstall("--uninstall")),
        ("QuietUninstallString", uninstall("--uninstall --silent")),
        // In kilobytes.
        (
            "EstimatedSize",
            Value::Number(u32::try_from(size / 1024).unwrap_or(u32::MAX)),
        ),
        ("NoModify", Value::Number(1)),
        ("NoRepair", Value::Number(1)),
    ]
}

#[cfg(test)]
mod tests {
    use super::{Value, values};
    use crate::Layout;
    use std::path::Path;

    #[test]
    fn windows_can_show_and_uninstall_it() {
        let layout = Layout::windows(Path::new("My Files"), Path::new("roaming"), None);
        let values = values(&layout, "0.5.3", 90 * 1024 * 1024 + 5);
        let value = |name: &str| {
            let found = values.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| value.clone()).unwrap()
        };
        let setup = layout.setup.as_ref().unwrap().display();
        assert_eq!(value("DisplayName"), Value::Text("veyveytool".into()));
        assert_eq!(value("DisplayVersion"), Value::Text("0.5.3".into()));
        assert_eq!(value("EstimatedSize"), Value::Number(90 * 1024));
        // Quoted, because the path may contain spaces.
        assert_eq!(
            value("UninstallString"),
            Value::Text(format!("\"{setup}\" --uninstall"))
        );
        assert_eq!(
            value("QuietUninstallString"),
            Value::Text(format!("\"{setup}\" --uninstall --silent"))
        );
        assert_eq!(
            value("InstallLocation"),
            Value::Text(layout.folder().display().to_string())
        );
    }
}
