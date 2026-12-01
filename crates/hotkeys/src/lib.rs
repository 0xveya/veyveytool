//! Register global hotkeys with the user's desktop.
//!
//! [`Desktop::detect`] reads the session environment. [`apply`] then writes
//! the bindings where that desktop expects them: a validated include for
//! niri, a `source`d file for Hyprland, custom keybindings via `gsettings` for
//! GNOME, Start-menu shortcuts with a shortcut key on Windows, and launchers
//! plus the Shortcuts settings for KDE Plasma. Every change to a user config
//! keeps a one-time backup, and `apply(.., remove = true, ..)` undoes it.
//!
//! The crate knows nothing about what a binding runs: callers pass a program
//! and its arguments.

use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

const NIRI_BEGIN: &str = "// veyveytool hotkeys begin\n";
const NIRI_END: &str = "// veyveytool hotkeys end\n";
const HYPR_LINE: &str = "source = ~/.config/hypr/veyveytool.conf # managed by veyveytool";
const GNOME_PREFIX: &str =
    "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/veyveytool";

/// Canonical, bounded combinations accepted by the shortcut editor.
pub fn combination(input: &str) -> Result<Option<String>> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    ensure!(input.len() <= 80, "Shortcut is too long");
    let parts: Vec<_> = input.split('+').map(str::trim).collect();
    let (key, modifiers) = parts.split_last().context("Enter a key combination")?;
    let mut flags = [false; 4];
    for modifier in modifiers {
        let index = match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => 0,
            "alt" => 1,
            "shift" => 2,
            "super" | "win" => 3,
            _ => anyhow::bail!("Use Ctrl, Alt, Shift or Super modifiers"),
        };
        ensure!(!flags[index], "Repeated modifier");
        flags[index] = true;
    }
    let key = key.to_ascii_uppercase();
    let function = key
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n));
    ensure!(
        function || (key.len() == 1 && key.bytes().all(|b| b.is_ascii_alphanumeric())),
        "Use a letter, digit or F1–F24"
    );
    ensure!(
        function || flags[0] || flags[1] || flags[3],
        "Letters and digits need Ctrl, Alt or Super"
    );
    let mut parts: Vec<&str> = ["Ctrl", "Alt", "Shift", "Super"]
        .into_iter()
        .enumerate()
        .filter_map(|(i, label)| flags[i].then_some(label))
        .collect();
    parts.push(&key);
    Ok(Some(parts.join("+")))
}

/// One global hotkey: a combination such as `Ctrl+Alt+F1` running a program.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub combo: String,
    /// Short human-readable name, shown in desktop shortcut settings.
    pub label: String,
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl Binding {
    /// The command as a single POSIX shell line.
    pub fn shell_line(&self) -> String {
        std::iter::once(self.program.display().to_string())
            .chain(self.args.iter().cloned())
            .map(|arg| {
                if !arg.is_empty()
                    && arg
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_./:,".contains(c))
                {
                    arg
                } else {
                    format!("'{}'", arg.replace('\'', "'\\''"))
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desktop {
    Niri,
    Hyprland,
    Kde,
    Gnome,
    Windows,
    Other,
}

impl Desktop {
    pub fn detect() -> Self {
        if cfg!(windows) {
            return Self::Windows;
        }
        let var = |name| std::env::var(name).unwrap_or_default().to_ascii_lowercase();
        if std::env::var_os("NIRI_SOCKET").is_some() {
            Self::Niri
        } else if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            Self::Hyprland
        } else if var("XDG_CURRENT_DESKTOP").contains("kde") {
            Self::Kde
        } else if var("XDG_CURRENT_DESKTOP").contains("gnome") {
            Self::Gnome
        } else {
            Self::Other
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Niri => "niri",
            Self::Hyprland => "Hyprland",
            Self::Kde => "KDE Plasma",
            Self::Gnome => "GNOME",
            Self::Windows => "Windows",
            Self::Other => "your desktop",
        }
    }

    /// Whether `apply` writes the bindings itself (vs. guiding the user).
    pub fn automatic(self) -> bool {
        !matches!(self, Self::Kde | Self::Other)
    }
}

/// `Ctrl+Alt+F1` in a desktop's own syntax.
pub fn render_combo(combo: &str, desktop: Desktop) -> Result<String> {
    let combo = combination(combo)?.context("Set a key combination first")?;
    let parts: Vec<&str> = combo.split('+').collect();
    let (key, modifiers) = parts.split_last().context("Empty combination")?;
    Ok(match desktop {
        Desktop::Niri => {
            let mut parts: Vec<String> = modifiers
                .iter()
                .map(|m| {
                    if *m == "Super" {
                        "Mod".into()
                    } else {
                        m.to_string()
                    }
                })
                .collect();
            parts.push(key.to_string());
            parts.join("+")
        }
        Desktop::Hyprland => format!(
            "{}, {key}",
            modifiers
                .iter()
                .map(|m| match *m {
                    "Ctrl" => "CTRL",
                    "Alt" => "ALT",
                    "Shift" => "SHIFT",
                    _ => "SUPER",
                })
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Desktop::Gnome => format!(
            "{}{key}",
            modifiers
                .iter()
                .map(|m| match *m {
                    "Ctrl" => "<Control>",
                    "Alt" => "<Alt>",
                    "Shift" => "<Shift>",
                    _ => "<Super>",
                })
                .collect::<String>()
        ),
        Desktop::Windows => {
            ensure!(
                !modifiers.contains(&"Super"),
                "Windows shortcut keys cannot use the Windows key"
            );
            format!("{}+{key}", modifiers.join("+").to_ascii_uppercase())
        }
        Desktop::Kde | Desktop::Other => combo.clone(),
    })
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn atomic_write(path: &Path, content: &str) -> Result<()> {
    let parent = path.parent().context("Missing parent directory")?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(content.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)
        .with_context(|| format!("Write {}", path.display()))?;
    Ok(())
}

fn backup_once(state: &Path, path: &Path, content: &str) -> Result<()> {
    let backup = state.join(format!(
        "{}.before-veyveytool",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config")
    ));
    if !backup.exists() {
        atomic_write(&backup, content)?;
    }
    Ok(())
}

/// Register (or with `remove`, unregister) `bindings` with `desktop`.
/// `state` is a private directory for managed files and backups.
pub fn apply(desktop: Desktop, bindings: &[Binding], remove: bool, state: &Path) -> Result<String> {
    for hotkey in bindings {
        combination(&hotkey.combo)
            .with_context(|| format!("{} ({})", hotkey.label, hotkey.combo))?;
    }
    match desktop {
        Desktop::Niri => apply_niri(bindings, state, remove),
        Desktop::Hyprland => apply_hyprland(bindings, remove, state),
        Desktop::Gnome => apply_gnome(bindings, remove),
        Desktop::Windows => apply_windows(bindings, remove),
        Desktop::Kde => apply_kde(bindings, remove),
        Desktop::Other => bail!(
            "Unknown desktop. Copy the commands and add them in your desktop's shortcut settings"
        ),
    }
}

fn apply_niri(bindings: &[Binding], state: &Path, remove: bool) -> Result<String> {
    let root = dirs::config_dir().context("Missing configuration directory")?;
    let main = std::env::var_os("NIRI_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("niri/config.kdl"));
    let managed = state.join("hotkeys-niri.kdl");
    let original = fs::read_to_string(&main).with_context(|| format!("Read {}", main.display()))?;
    let base = match (original.find(NIRI_BEGIN), original.find(NIRI_END)) {
        (None, None) => original.clone(),
        (Some(begin), Some(end)) if begin < end => {
            format!(
                "{}{}",
                &original[..begin],
                &original[end + NIRI_END.len()..]
            )
        }
        _ => bail!(
            "Incomplete veyveytool include in {}; fix it by hand",
            main.display()
        ),
    };
    let mut binds = String::from("// Managed by veyveytool: global hotkeys\nbinds {\n");
    for hotkey in bindings.iter() {
        let spawn = std::iter::once(hotkey.program.display().to_string())
            .chain(hotkey.args.iter().cloned())
            .map(|arg| quote(&arg))
            .collect::<Vec<_>>()
            .join(" ");
        binds.push_str(&format!(
            "    {} repeat=false {{ spawn {spawn}; }}\n",
            render_combo(&hotkey.combo, Desktop::Niri)?
        ));
    }
    binds.push_str("}\n");
    let include = format!(
        "{NIRI_BEGIN}include {}\n{NIRI_END}",
        quote(managed.to_str().context("Path is not UTF-8")?)
    );
    let candidate = if remove {
        base.clone()
    } else {
        format!("{include}{base}")
    };
    // Validate a staged copy before touching the real configuration.
    let parent = main.parent().context("Missing Niri config directory")?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    let staged_binds = tempfile::NamedTempFile::new_in(parent)?;
    fs::write(staged_binds.path(), &binds)?;
    staged.write_all(
        candidate
            .replace(
                &quote(managed.to_str().unwrap_or_default()),
                &quote(staged_binds.path().to_str().unwrap_or_default()),
            )
            .as_bytes(),
    )?;
    let output = Command::new("niri")
        .args(["validate", "--config"])
        .arg(staged.path())
        .output()
        .context("Run niri validate")?;
    ensure!(
        output.status.success(),
        "niri rejected the bindings: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    backup_once(state, &main, &original)?;
    if !remove {
        atomic_write(&managed, &binds)?;
    }
    atomic_write(&main, &candidate)?;
    Ok(if remove {
        "Removed veyveytool hotkeys from niri".into()
    } else {
        format!(
            "Added {} to niri (your own binds win on conflicts)",
            count(bindings.len(), "hotkey")
        )
    })
}

fn apply_hyprland(bindings: &[Binding], remove: bool, state: &Path) -> Result<String> {
    let dir = dirs::config_dir()
        .context("Missing configuration directory")?
        .join("hypr");
    let main = dir.join("hyprland.conf");
    let managed = dir.join("veyveytool.conf");
    let original = fs::read_to_string(&main).with_context(|| format!("Read {}", main.display()))?;
    let base: String = original
        .lines()
        .filter(|line| line.trim() != HYPR_LINE)
        .map(|line| format!("{line}\n"))
        .collect();
    if remove {
        backup_once(state, &main, &original)?;
        atomic_write(&main, &base)?;
        let _ = fs::remove_file(&managed);
    } else {
        let mut binds = String::from("# Managed by veyveytool: global hotkeys\n");
        for hotkey in bindings.iter() {
            binds.push_str(&format!(
                "bind = {}, exec, {}\n",
                render_combo(&hotkey.combo, Desktop::Hyprland)?,
                hotkey.shell_line()
            ));
        }
        atomic_write(&managed, &binds)?;
        backup_once(state, &main, &original)?;
        atomic_write(&main, &format!("{base}{HYPR_LINE}\n"))?;
    }
    let _ = Command::new("hyprctl").arg("reload").status();
    Ok(if remove {
        "Removed veyveytool hotkeys from Hyprland".into()
    } else {
        format!(
            "Added {} to Hyprland and reloaded it",
            count(bindings.len(), "hotkey")
        )
    })
}

fn apply_gnome(bindings: &[Binding], remove: bool) -> Result<String> {
    let schema = "org.gnome.settings-daemon.plugins.media-keys";
    let output = Command::new("gsettings")
        .args(["get", schema, "custom-keybindings"])
        .output()
        .context("Run gsettings")?;
    ensure!(
        output.status.success(),
        "gsettings could not read custom shortcuts"
    );
    let current = String::from_utf8_lossy(&output.stdout);
    let mut paths: Vec<String> = current
        .trim()
        .trim_start_matches("@as")
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .split(',')
        .map(|p| p.trim().trim_matches('\'').to_owned())
        .filter(|p| !p.is_empty() && !p.starts_with(GNOME_PREFIX))
        .collect();
    if !remove {
        for (index, hotkey) in bindings.iter().enumerate() {
            let path = format!("{GNOME_PREFIX}{index}/");
            let relocatable = format!("{schema}.custom-keybinding:{path}");
            for (key, value) in [
                ("name", format!("veyveytool: {}", hotkey.label)),
                ("command", hotkey.shell_line()),
                ("binding", render_combo(&hotkey.combo, Desktop::Gnome)?),
            ] {
                let status = Command::new("gsettings")
                    .args(["set", &relocatable, key, &value])
                    .status()?;
                ensure!(
                    status.success(),
                    "gsettings rejected {key} for {}",
                    hotkey.label
                );
            }
            paths.push(path);
        }
    }
    let list = format!(
        "[{}]",
        paths
            .iter()
            .map(|p| format!("'{p}'"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let status = Command::new("gsettings")
        .args(["set", schema, "custom-keybindings", &list])
        .status()?;
    ensure!(
        status.success(),
        "gsettings could not save custom shortcuts"
    );
    Ok(if remove {
        "Removed veyveytool shortcuts from GNOME".into()
    } else {
        format!(
            "Added {} to GNOME",
            count(bindings.len(), "custom shortcut")
        )
    })
}

fn apply_windows(bindings: &[Binding], remove: bool) -> Result<String> {
    let start = dirs::data_dir()
        .context("Missing AppData directory")?
        .join("Microsoft/Windows/Start Menu/Programs/veyveytool hotkeys");
    if start.exists() {
        fs::remove_dir_all(&start)?;
    }
    if remove {
        return Ok("Removed veyveytool hotkey shortcuts".into());
    }
    fs::create_dir_all(&start)?;
    for (index, hotkey) in bindings.iter().enumerate() {
        let link = start.join(format!("{index:02} {}.lnk", hotkey.label));
        let script = format!(
            "$s=(New-Object -ComObject WScript.Shell).CreateShortcut({}); $s.TargetPath={}; $s.Arguments={}; $s.Hotkey={}; $s.WindowStyle=7; $s.Save()",
            ps(&link.display().to_string()),
            ps(&hotkey.program.display().to_string()),
            ps(&hotkey.args.join(" ")),
            ps(&render_combo(&hotkey.combo, Desktop::Windows)?),
        );
        let status = Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .status()
            .context("Run PowerShell")?;
        ensure!(
            status.success(),
            "Could not create the shortcut for {}",
            hotkey.label
        );
    }
    Ok(format!(
        "Added {} Start menu shortcuts with hotkeys",
        bindings.len()
    ))
}

fn apply_kde(bindings: &[Binding], remove: bool) -> Result<String> {
    let dir = dirs::data_dir()
        .context("Missing data directory")?
        .join("applications");
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("veyveytool-hotkey-")
        {
            let _ = fs::remove_file(entry.path());
        }
    }
    if remove {
        return Ok("Removed veyveytool hotkey launchers".into());
    }
    for (index, hotkey) in bindings.iter().enumerate() {
        atomic_write(
            &dir.join(format!("veyveytool-hotkey-{index}.desktop")),
            &format!(
                "[Desktop Entry]\nType=Application\nName=veyveytool: {}\nExec={}\nIcon=veyveytool\nNoDisplay=false\nX-KDE-Shortcuts={}\n",
                hotkey.label,
                hotkey.shell_line(),
                hotkey.combo
            ),
        )?;
    }
    let _ = Command::new("kbuildsycoca6").status();
    open_settings(Desktop::Kde)?;
    Ok(format!(
        "Created {} launchers; assign or confirm their shortcuts in the Shortcuts settings that just opened",
        bindings.len()
    ))
}

fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn ps(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Open the desktop's own shortcut settings or configuration file.
pub fn open_settings(desktop: Desktop) -> Result<()> {
    let config = dirs::config_dir().context("Missing configuration directory")?;
    let (program, args): (&str, Vec<String>) = match desktop {
        Desktop::Kde => ("systemsettings", vec!["kcm_keys".into()]),
        Desktop::Gnome => ("gnome-control-center", vec!["keyboard".into()]),
        Desktop::Niri => (
            "xdg-open",
            vec![
                std::env::var("NIRI_CONFIG")
                    .unwrap_or_else(|_| config.join("niri/config.kdl").display().to_string()),
            ],
        ),
        Desktop::Hyprland => (
            "xdg-open",
            vec![config.join("hypr/hyprland.conf").display().to_string()],
        ),
        Desktop::Windows => ("explorer", vec!["ms-settings:".into()]),
        Desktop::Other => bail!("No known shortcut settings for this desktop"),
    };
    Command::new(program)
        .args(args)
        .spawn()
        .with_context(|| format!("Open {program}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_render_for_each_desktop() {
        assert_eq!(
            render_combo("ctrl+alt+f1", Desktop::Niri).unwrap(),
            "Ctrl+Alt+F1"
        );
        assert_eq!(
            render_combo("Super+Shift+K", Desktop::Niri).unwrap(),
            "Shift+Mod+K"
        );
        assert_eq!(
            render_combo("Ctrl+Alt+F1", Desktop::Hyprland).unwrap(),
            "CTRL ALT, F1"
        );
        assert_eq!(
            render_combo("Ctrl+Alt+F1", Desktop::Gnome).unwrap(),
            "<Control><Alt>F1"
        );
        assert_eq!(
            render_combo("Ctrl+Alt+K", Desktop::Windows).unwrap(),
            "CTRL+ALT+K"
        );
        assert!(render_combo("Super+K", Desktop::Windows).is_err());
        assert!(render_combo("", Desktop::Niri).is_err());
        assert!(combination("K").is_err());
    }

    #[test]
    fn shell_lines_quote_arguments() {
        let binding = Binding {
            combo: "Ctrl+Alt+F1".into(),
            label: "no-death".into(),
            program: "/opt/vey tool/veyveytool".into(),
            args: vec!["command".into(), "run".into(), "it's".into()],
        };
        assert_eq!(
            binding.shell_line(),
            "'/opt/vey tool/veyveytool' command run 'it'\\''s'"
        );
    }
}
