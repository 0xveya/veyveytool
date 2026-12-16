//! Register global hotkeys with the user's desktop.
//!
//! [`Desktop::detect`] reads the session environment. [`apply`] then writes
//! the bindings where that desktop expects them: a validated include for
//! niri, a `source`d file for Hyprland, custom keybindings via `gsettings` for
//! GNOME, an in-process hook on Windows, and launchers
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

/// Named keys beyond letters, digits and F1–F24:
/// (canonical name, xkb keysym, Windows virtual-key name, may be used bare).
const NAMED_KEYS: &[(&str, &str, &str, bool)] = &[
    ("Space", "space", "SPACE", false),
    ("Insert", "Insert", "INSERT", false),
    ("Delete", "Delete", "DELETE", false),
    ("Home", "Home", "HOME", false),
    ("End", "End", "END", false),
    ("PageUp", "Page_Up", "PRIOR", false),
    ("PageDown", "Page_Down", "NEXT", false),
    ("Up", "Up", "UP", false),
    ("Down", "Down", "DOWN", false),
    ("Left", "Left", "LEFT", false),
    ("Right", "Right", "RIGHT", false),
    ("Pause", "Pause", "PAUSE", true),
    ("ScrollLock", "Scroll_Lock", "SCROLL", true),
    ("Num0", "KP_0", "NUMPAD0", true),
    ("Num1", "KP_1", "NUMPAD1", true),
    ("Num2", "KP_2", "NUMPAD2", true),
    ("Num3", "KP_3", "NUMPAD3", true),
    ("Num4", "KP_4", "NUMPAD4", true),
    ("Num5", "KP_5", "NUMPAD5", true),
    ("Num6", "KP_6", "NUMPAD6", true),
    ("Num7", "KP_7", "NUMPAD7", true),
    ("Num8", "KP_8", "NUMPAD8", true),
    ("Num9", "KP_9", "NUMPAD9", true),
    ("NumAdd", "KP_Add", "ADD", true),
    ("NumSubtract", "KP_Subtract", "SUBTRACT", true),
    ("NumMultiply", "KP_Multiply", "MULTIPLY", true),
    ("NumDivide", "KP_Divide", "DIVIDE", true),
    ("NumDecimal", "KP_Decimal", "DECIMAL", true),
    ("Minus", "minus", "OEM_MINUS", false),
    ("Equal", "equal", "OEM_PLUS", false),
    ("BracketLeft", "bracketleft", "OEM_4", false),
    ("BracketRight", "bracketright", "OEM_6", false),
    ("Semicolon", "semicolon", "OEM_1", false),
    ("Quote", "apostrophe", "OEM_7", false),
    ("Comma", "comma", "OEM_COMMA", false),
    ("Period", "period", "OEM_PERIOD", false),
    ("Slash", "slash", "OEM_2", false),
    ("Backslash", "backslash", "OEM_5", false),
    ("Grave", "grave", "OEM_3", false),
];

/// Every key name `combination` accepts besides letters, digits and F-keys.
pub fn named_keys() -> impl Iterator<Item = &'static str> {
    NAMED_KEYS.iter().map(|(name, ..)| *name)
}

fn named(key: &str) -> Option<&'static (&'static str, &'static str, &'static str, bool)> {
    let key = key.to_ascii_lowercase();
    let alias = match key.as_str() {
        "pgup" | "prior" => "pageup",
        "pgdn" | "next" => "pagedown",
        "ins" => "insert",
        "del" => "delete",
        "-" => "minus",
        "=" => "equal",
        "[" => "bracketleft",
        "]" => "bracketright",
        ";" => "semicolon",
        "'" => "quote",
        "," => "comma",
        "." => "period",
        "/" => "slash",
        "\\" => "backslash",
        "`" => "grave",
        "kp0" | "numpad0" => "num0",
        other => other,
    };
    NAMED_KEYS
        .iter()
        .find(|(name, ..)| name.eq_ignore_ascii_case(alias))
}

/// Canonical, bounded combinations accepted by the shortcut editor, such as
/// `Ctrl+Alt+F1`, `Shift+PageUp` or `Num5`.
pub fn combination(input: &str) -> Result<Option<String>> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    ensure!(input.len() <= 80, "Shortcut is too long");
    // "Ctrl++" style input is not supported; use "Ctrl+Equal".
    let parts: Vec<_> = input.split('+').map(str::trim).collect();
    let (key, modifiers) = parts.split_last().context("Enter a key combination")?;
    let mut flags = [false; 4];
    for modifier in modifiers {
        let index = match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => 0,
            "alt" => 1,
            "shift" => 2,
            "super" | "win" | "mod" | "meta" => 3,
            _ => anyhow::bail!("Use Ctrl, Alt, Shift or Super modifiers"),
        };
        ensure!(!flags[index], "Repeated modifier");
        flags[index] = true;
    }
    let upper = key.to_ascii_uppercase();
    let function = upper
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n));
    let (key, bare) = if function {
        (upper, true)
    } else if upper.len() == 1 && upper.bytes().all(|b| b.is_ascii_alphanumeric()) {
        (upper, false)
    } else if let Some((name, _, _, bare)) = named(key) {
        ((*name).to_owned(), *bare)
    } else {
        anyhow::bail!("Use a letter, digit, F1–F24 or a named key such as PageUp or Num5")
    };
    ensure!(
        bare || flags[0] || flags[1] || flags[3],
        "{key} needs Ctrl, Alt or Super so typing is not captured"
    );
    let mut parts: Vec<&str> = ["Ctrl", "Alt", "Shift", "Super"]
        .into_iter()
        .enumerate()
        .filter_map(|(i, label)| flags[i].then_some(label))
        .collect();
    parts.push(&key);
    Ok(Some(parts.join("+")))
}

/// The key part of a canonical combination in xkb keysym spelling.
fn xkb_key(key: &str) -> String {
    named(key).map_or_else(|| key.to_owned(), |(_, xkb, ..)| (*xkb).to_owned())
}

/// A combination from a toolkit key event: `key` is the pressed key's name
/// (`"a"`, `"f5"`, `"pageup"`, `"-"`), with the held modifiers. Returns
/// `None` for lone modifier presses so callers keep waiting for a real key.
pub fn from_keystroke(
    key: &str,
    ctrl: bool,
    alt: bool,
    shift: bool,
    super_: bool,
) -> Option<String> {
    let key = match key.to_ascii_lowercase().as_str() {
        "control" | "ctrl" | "alt" | "shift" | "super" | "cmd" | "meta" | "platform" | "fn" => {
            return None;
        }
        other => other.to_owned(),
    };
    let mut text = String::new();
    for (on, name) in [
        (ctrl, "Ctrl+"),
        (alt, "Alt+"),
        (shift, "Shift+"),
        (super_, "Super+"),
    ] {
        if on {
            text.push_str(name);
        }
    }
    text.push_str(&key);
    Some(text)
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

    /// Whether hotkeys are captured by the running process ([`listen`])
    /// instead of being handed to the desktop.
    pub fn in_process(self) -> bool {
        self == Self::Windows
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
            parts.push(xkb_key(key));
            parts.join("+")
        }
        Desktop::Hyprland => format!(
            "{}, {}",
            modifiers
                .iter()
                .map(|m| match *m {
                    "Ctrl" => "CTRL",
                    "Alt" => "ALT",
                    "Shift" => "SHIFT",
                    _ => "SUPER",
                })
                .collect::<Vec<_>>()
                .join(" "),
            xkb_key(key)
        ),
        Desktop::Gnome => format!(
            "{}{}",
            modifiers
                .iter()
                .map(|m| match *m {
                    "Ctrl" => "<Control>",
                    "Alt" => "<Alt>",
                    "Shift" => "<Shift>",
                    _ => "<Super>",
                })
                .collect::<String>(),
            xkb_key(key)
        ),
        Desktop::Windows => {
            let mut parts: Vec<String> = modifiers
                .iter()
                .map(|m| {
                    if *m == "Super" {
                        "WIN".into()
                    } else {
                        m.to_ascii_uppercase()
                    }
                })
                .collect();
            parts
                .push(named(key).map_or_else(|| key.to_string(), |(_, _, vk, _)| (*vk).to_owned()));
            parts.join("+")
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

/// Windows hotkeys are not written anywhere: the running app (or
/// `hotkeys listen`) registers them with a low-level keyboard hook, which
/// also fires over borderless and exclusive fullscreen games. Earlier
/// versions created Start menu shortcuts; remove those so keys do not fire
/// twice.
fn apply_windows(bindings: &[Binding], remove: bool) -> Result<String> {
    if let Some(data) = dirs::data_dir() {
        let legacy = data.join("Microsoft/Windows/Start Menu/Programs/veyveytool hotkeys");
        if legacy.exists() {
            fs::remove_dir_all(&legacy)?;
        }
    }
    if remove {
        return Ok("Hotkeys are paused; turn them on again with Apply".into());
    }
    for binding in bindings {
        render_combo(&binding.combo, Desktop::Windows)
            .with_context(|| format!("{} ({})", binding.label, binding.combo))?;
    }
    Ok(format!(
        "{} active while veyveytool is open, including over fullscreen games",
        count(bindings.len(), "hotkey")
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

/// Process-wide hotkeys captured with a low-level keyboard hook
/// (`WH_KEYBOARD_LL`). Unlike `RegisterHotKey`, the hook sees keys before games
/// that read raw input, so bindings keep working in borderless or exclusive
/// fullscreen. Matching keys are swallowed so the game does not also see them.
///
/// One hook is installed for the life of the process; each call swaps the
/// table it matches against. Each fired binding sends its index into `combos`
/// on the returned channel. Dropping the [`Listener`] (or calling `listen`
/// again) retires the previous table and channel. Duplicate combinations are
/// allowed; the first one wins.
#[cfg(windows)]
pub fn listen(combos: &[String]) -> Result<(Listener, std::sync::mpsc::Receiver<usize>)> {
    let mut table = Vec::with_capacity(combos.len());
    for (index, combo) in combos.iter().enumerate() {
        let rendered = render_combo(combo, Desktop::Windows)?;
        let mut names: Vec<&str> = rendered.split('+').collect();
        let key = names.pop().context("Empty combination")?;
        let mut mods = 0u8;
        for name in names {
            mods |= match name {
                "CTRL" => win::CTRL,
                "ALT" => win::ALT,
                "SHIFT" => win::SHIFT,
                _ => win::WIN,
            };
        }
        let vk = win::vk(key).with_context(|| format!("No Windows key code for {key}"))?;
        table.push(win::Entry { vk, mods, index });
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let generation = win::install(table, sender)?;
    Ok((Listener { generation }, receiver))
}

/// Keeps a [`listen`] table active; dropping it disables those hotkeys.
#[cfg(windows)]
pub struct Listener {
    generation: u64,
}

#[cfg(windows)]
impl Drop for Listener {
    fn drop(&mut self) {
        win::retire(self.generation);
    }
}

/// Let the shortcut editor receive existing bindings without running them.
#[cfg(windows)]
pub use win::recording as set_recording;

#[cfg(windows)]
mod win {
    use anyhow::{Result, bail};
    use std::sync::{Mutex, OnceLock, mpsc::Sender};
    use windows_sys::Win32::{
        Foundation::{LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU,
                VK_RSHIFT, VK_RWIN,
            },
            WindowsAndMessaging::{
                CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG,
                SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
                WM_SYSKEYDOWN, WM_SYSKEYUP,
            },
        },
    };

    pub const CTRL: u8 = 1;
    pub const ALT: u8 = 2;
    pub const SHIFT: u8 = 4;
    pub const WIN: u8 = 8;

    #[derive(Clone, Copy)]
    pub struct Entry {
        pub vk: u32,
        pub mods: u8,
        pub index: usize,
    }

    const MODIFIERS: [(u16, u8); 8] = [
        (VK_LCONTROL, CTRL),
        (VK_RCONTROL, CTRL),
        (VK_LMENU, ALT),
        (VK_RMENU, ALT),
        (VK_LSHIFT, SHIFT),
        (VK_RSHIFT, SHIFT),
        (VK_LWIN, WIN),
        (VK_RWIN, WIN),
    ];

    struct Table {
        generation: u64,
        entries: Vec<Entry>,
        sender: Option<Sender<usize>>,
        /// Trigger keys currently held after a match: swallow their repeats
        /// and key-up, and fire only once per press.
        held: Vec<u32>,
        modifiers: [bool; MODIFIERS.len()],
        recording: bool,
    }

    fn table() -> &'static Mutex<Table> {
        static TABLE: OnceLock<Mutex<Table>> = OnceLock::new();
        TABLE.get_or_init(|| {
            Mutex::new(Table {
                generation: 0,
                entries: Vec::new(),
                sender: None,
                held: Vec::new(),
                modifiers: [false; MODIFIERS.len()],
                recording: false,
            })
        })
    }

    /// Windows virtual-key code for a name produced by `render_combo`.
    pub fn vk(name: &str) -> Option<u32> {
        let bytes = name.as_bytes();
        if bytes.len() == 1 && bytes[0].is_ascii_alphanumeric() {
            return Some(u32::from(bytes[0].to_ascii_uppercase()));
        }
        if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok())
            && (1..=24).contains(&n)
        {
            return Some(0x70 + n - 1);
        }
        if let Some(n) = name
            .strip_prefix("NUMPAD")
            .and_then(|n| n.parse::<u32>().ok())
            && n <= 9
        {
            return Some(0x60 + n);
        }
        Some(match name {
            "SPACE" => 0x20,
            "PRIOR" => 0x21,
            "NEXT" => 0x22,
            "END" => 0x23,
            "HOME" => 0x24,
            "LEFT" => 0x25,
            "UP" => 0x26,
            "RIGHT" => 0x27,
            "DOWN" => 0x28,
            "INSERT" => 0x2D,
            "DELETE" => 0x2E,
            "MULTIPLY" => 0x6A,
            "ADD" => 0x6B,
            "SUBTRACT" => 0x6D,
            "DECIMAL" => 0x6E,
            "DIVIDE" => 0x6F,
            "PAUSE" => 0x13,
            "SCROLL" => 0x91,
            "OEM_1" => 0xBA,
            "OEM_PLUS" => 0xBB,
            "OEM_COMMA" => 0xBC,
            "OEM_MINUS" => 0xBD,
            "OEM_PERIOD" => 0xBE,
            "OEM_2" => 0xBF,
            "OEM_3" => 0xC0,
            "OEM_4" => 0xDB,
            "OEM_5" => 0xDC,
            "OEM_6" => 0xDD,
            "OEM_7" => 0xDE,
            _ => return None,
        })
    }

    pub fn recording(active: bool) {
        if let Ok(mut table) = table().lock() {
            table.recording = active;
        }
    }

    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a
            // KBDLLHOOKSTRUCT owned by the system for this call.
            let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            let message = wparam as u32;
            let is_down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
            let is_up = message == WM_KEYUP || message == WM_SYSKEYUP;
            if let Ok(mut table) = table().lock() {
                // Async key state may still be stale inside the low-level hook.
                // Keep both sides separately so releasing one leaves the other held.
                if let Some(i) = MODIFIERS
                    .iter()
                    .position(|&(vk, _)| u32::from(vk) == info.vkCode)
                {
                    table.modifiers[i] = is_down;
                }
                if is_up && let Some(i) = table.held.iter().position(|v| *v == info.vkCode) {
                    table.held.remove(i);
                    return 1;
                }
                if is_down {
                    if table.held.contains(&info.vkCode) {
                        return 1; // auto-repeat of a matched trigger
                    }
                    let mods = MODIFIERS
                        .iter()
                        .zip(table.modifiers)
                        .filter_map(|(&(_, bit), down)| down.then_some(bit))
                        .fold(0, |mask, bit| mask | bit);
                    if !table.recording
                        && let Some(entry) = table
                            .entries
                            .iter()
                            .find(|e| e.vk == info.vkCode && e.mods == mods)
                            .copied()
                    {
                        if let Some(sender) = &table.sender {
                            let _ = sender.send(entry.index);
                        }
                        table.held.push(info.vkCode);
                        return 1;
                    }
                }
            }
        }
        // SAFETY: forwarding the unmodified arguments to the next hook.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
    }

    /// Install the hook thread once, then swap in `entries`.
    pub fn install(entries: Vec<Entry>, sender: Sender<usize>) -> Result<u64> {
        static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
        let started = STARTED.get_or_init(|| {
            let (ready, wait) = std::sync::mpsc::sync_channel(1);
            std::thread::Builder::new()
                .name("veyveytool-hotkeys".into())
                .spawn(move || {
                    // SAFETY: installs a process-wide low-level hook whose
                    // callback only touches the table above; the message loop
                    // below keeps it serviced for the life of the process.
                    let handle = unsafe {
                        SetWindowsHookExW(
                            WH_KEYBOARD_LL,
                            Some(hook),
                            GetModuleHandleW(std::ptr::null()),
                            0,
                        )
                    };
                    if handle.is_null() {
                        let _ = ready.send(Err(std::io::Error::last_os_error()));
                        return;
                    }
                    // Include modifiers already held when listening starts.
                    let initial = MODIFIERS.map(|(vk, _)| {
                        // SAFETY: all entries are valid virtual keys.
                        unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
                    });
                    if let Ok(mut table) = table().lock() {
                        table.modifiers = initial;
                    }
                    let _ = ready.send(Ok(()));
                    let mut msg: MSG = unsafe { std::mem::zeroed() };
                    // SAFETY: standard message pump for this thread.
                    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                        unsafe {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            match wait.recv() {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(format!("Install keyboard hook: {error}")),
                _ => Err("Could not install the keyboard hook".into()),
            }
        });
        if let Err(error) = started {
            bail!("{error}");
        }
        let mut table = table()
            .lock()
            .map_err(|_| anyhow::anyhow!("Hotkey table poisoned"))?;
        table.generation += 1;
        table.entries = entries;
        table.sender = Some(sender);
        Ok(table.generation)
    }

    /// Disable the table installed as `generation`, if it is still current.
    pub fn retire(generation: u64) {
        if let Ok(mut table) = table().lock()
            && table.generation == generation
        {
            table.entries.clear();
            table.sender = None;
        }
    }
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
        assert_eq!(render_combo("Super+K", Desktop::Windows).unwrap(), "WIN+K");
        assert_eq!(
            render_combo("alt+pgup", Desktop::Niri).unwrap(),
            "Alt+Page_Up"
        );
        assert_eq!(render_combo("Num5", Desktop::Windows).unwrap(), "NUMPAD5");
        assert_eq!(combination("ctrl+-").unwrap().unwrap(), "Ctrl+Minus");
        assert!(combination("Minus").is_err());
        assert!(combination("Up").is_err());
        assert_eq!(combination("ctrl+up").unwrap().unwrap(), "Ctrl+Up");
        assert_eq!(
            from_keystroke("pageup", false, false, true, false).as_deref(),
            Some("Shift+pageup")
        );
        assert!(from_keystroke("shift", false, false, true, false).is_none());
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
