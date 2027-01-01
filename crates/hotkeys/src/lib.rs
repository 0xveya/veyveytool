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
#![allow(
    clippy::disallowed_methods,
    reason = "the desktop's settings are always the user's own"
)]

use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

const NIRI_BEGIN: &str = "// veyveytool hotkeys begin\n";
const NIRI_END: &str = "// veyveytool hotkeys end\n";
const HYPR_MARK: &str = "# managed by veyveytool";
const GNOME_SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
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
    ("IntlBackslash", "less", "OEM_102", false),
];

/// Keys that can be a hotkey alone though they're there to be held with others.
/// Only while the attached game has the focus, where nobody types.
pub const ALONE: [&str; 2] = ["RShift", "RCtrl"];

/// Whether a canonical combination is one of [`ALONE`].
pub fn is_alone(combo: &str) -> bool {
    ALONE.contains(&combo)
}

/// Every key name `combination` accepts besides letters, digits and F-keys.
pub fn named_keys() -> impl Iterator<Item = &'static str> {
    NAMED_KEYS.iter().map(|(name, ..)| *name)
}

fn named(key: &str) -> Option<&'static (&'static str, &'static str, &'static str, bool)> {
    let key = key.to_ascii_lowercase();
    let alias = match key.as_str() {
        "page_up" | "pgup" | "prior" => "pageup",
        "page_down" | "pgdn" | "next" => "pagedown",
        "scroll_lock" | "scroll" => "scrolllock",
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
        "kp0" | "kp_0" | "numpad0" | "numpad_0" => "num0",
        "kp1" | "kp_1" | "numpad1" | "numpad_1" => "num1",
        "kp2" | "kp_2" | "numpad2" | "numpad_2" => "num2",
        "kp3" | "kp_3" | "numpad3" | "numpad_3" => "num3",
        "kp4" | "kp_4" | "numpad4" | "numpad_4" => "num4",
        "kp5" | "kp_5" | "numpad5" | "numpad_5" => "num5",
        "kp6" | "kp_6" | "numpad6" | "numpad_6" => "num6",
        "kp7" | "kp_7" | "numpad7" | "numpad_7" => "num7",
        "kp8" | "kp_8" | "numpad8" | "numpad_8" => "num8",
        "kp9" | "kp_9" | "numpad9" | "numpad_9" => "num9",
        "kpadd" | "kp_add" | "numpadadd" | "numpad_add" | "add" => "numadd",
        "kpsubtract" | "kp_subtract" | "numpadsubtract" | "numpad_subtract" | "subtract" => {
            "numsubtract"
        }
        "kpmultiply" | "kp_multiply" | "numpadmultiply" | "numpad_multiply" | "multiply" => {
            "nummultiply"
        }
        "kpdivide" | "kp_divide" | "numpaddivide" | "numpad_divide" | "divide" => "numdivide",
        "kpdecimal" | "kp_decimal" | "numpaddecimal" | "numpad_decimal" | "decimal"
        | "separator" => "numdecimal",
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
    match input.to_ascii_lowercase().as_str() {
        "rshift" | "right shift" | "shift_r" => return Ok(Some(ALONE[0].into())),
        "rctrl" | "right ctrl" | "control_r" => return Ok(Some(ALONE[1].into())),
        _ => {}
    }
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

/// Every keysym the key has. One on the keypad has another without Num Lock or
/// with Shift, and the decimal key also has one of some layouts, like German.
/// niri looks for the one it has right now, Hyprland for the one without.
fn xkb_keys(key: &str) -> Vec<String> {
    let others: &[&str] = match key {
        "Num0" => &["KP_Insert"],
        "Num1" => &["KP_End"],
        "Num2" => &["KP_Down"],
        "Num3" => &["KP_Next"],
        "Num4" => &["KP_Left"],
        "Num5" => &["KP_Begin"],
        "Num6" => &["KP_Right"],
        "Num7" => &["KP_Home"],
        "Num8" => &["KP_Up"],
        "Num9" => &["KP_Prior"],
        "NumDecimal" => &["KP_Delete", "KP_Separator"],
        _ => &[],
    };
    std::iter::once(xkb_key(key))
        .chain(others.iter().map(|key| (*key).to_owned()))
        .collect()
}

/// The combination in the syntax of `desktop`, once for each keysym its key
/// may have there.
fn render_all(combo: &str, desktop: Desktop) -> Result<Vec<String>> {
    let first = render_combo(combo, desktop)?;
    let combo = combination(combo)?.context("Set a key combination first")?;
    let key = combo.rsplit('+').next().unwrap_or_default();
    let modifiers = first.strip_suffix(&xkb_key(key)).unwrap_or_default();
    Ok(xkb_keys(key)
        .into_iter()
        .map(|key| format!("{modifiers}{key}"))
        .collect())
}

/// A combination from a toolkit key event: `key` is the pressed key's name
/// (`"a"`, `"f5"`, `"pageup"`, `"-"`), with the held modifiers. Returns
/// `None` for lone modifier presses so callers keep waiting for a real key.
/// Unshifts US shifted symbols (GPUI folds Shift into `!`, `_`, `+`, etc. and
/// clears `shift`) so shortcuts like `Ctrl+Shift+1` or `Ctrl+Shift+Equal`
/// record cleanly. A digit alone is one of the keypad, as GPUI calls both the
/// same and no other can be used without a modifier.
pub fn from_keystroke(
    key: &str,
    ctrl: bool,
    alt: bool,
    shift: bool,
    super_: bool,
) -> Option<String> {
    let lower = key.to_ascii_lowercase();
    let (base, implied_shift) = match lower.as_str() {
        "control" | "ctrl" | "alt" | "shift" | "super" | "cmd" | "meta" | "platform" | "fn" => {
            return None;
        }
        "!" => ("1", true),
        "@" => ("2", true),
        "#" => ("3", true),
        "$" => ("4", true),
        "%" => ("5", true),
        "^" => ("6", true),
        "&" => ("7", true),
        "*" => ("8", true),
        "(" => ("9", true),
        ")" => ("0", true),
        "_" => ("Minus", true),
        "+" => ("Equal", true),
        "{" => ("BracketLeft", true),
        "}" => ("BracketRight", true),
        ":" => ("Semicolon", true),
        "\"" => ("Quote", true),
        "<" => ("Comma", true),
        ">" => ("Period", true),
        "?" => ("Slash", true),
        "|" => ("Backslash", true),
        "~" => ("Grave", true),
        other => (other, false),
    };
    let is_digit = matches!(base.as_bytes(), [b'0'..=b'9']);
    if is_digit && !(ctrl || alt || shift || implied_shift || super_) {
        return Some(format!("Num{base}"));
    }
    let mut text = String::new();
    for (on, name) in [
        (ctrl, "Ctrl+"),
        (alt, "Alt+"),
        (shift || implied_shift, "Shift+"),
        (super_, "Super+"),
    ] {
        if on {
            text.push_str(name);
        }
    }
    text.push_str(base);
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
    if is_alone(&combo) {
        ensure!(
            desktop == Desktop::Windows,
            "{combo} alone isn't for desktops"
        );
        return Ok(combo.to_ascii_uppercase());
    }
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

/// Put `content` in the file at `path`, whole or not at all. A link, as people
/// keep to their dotfiles, stays one, and so do the file's permissions.
pub fn atomic_write(path: &Path, content: &str) -> Result<()> {
    let real = path.canonicalize();
    let path = real.as_deref().unwrap_or(path);
    let parent = path.parent().context("Missing parent directory")?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(content.as_bytes())?;
    if let Ok(old) = path.metadata() {
        file.as_file().set_permissions(old.permissions())?;
    }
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
    leave_alone(desktop)?;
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

/// Refuses to change the settings of `desktop` for a veyveytool that keeps
/// everything in a folder of its own: its keys would replace those of the
/// user's.
fn leave_alone(desktop: Desktop) -> Result<()> {
    ensure!(
        desktop.in_process() || veyveytool_folders::home().is_none(),
        "The hotkeys of your desktop stay as they are in a dev run"
    );
    Ok(())
}

/// Whether `desktop` has hotkeys from an earlier [`apply`]. On KDE, where each
/// one is confirmed by hand, and where nothing is written, it's `false`.
pub fn is_applied(desktop: Desktop) -> Result<bool> {
    let has = |path: PathBuf, mark: &str| match fs::read_to_string(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        text => Ok(text
            .with_context(|| format!("Read {}", path.display()))?
            .contains(mark)),
    };
    if leave_alone(desktop).is_err() {
        return Ok(false);
    }
    match desktop {
        Desktop::Niri => has(niri_config()?, NIRI_BEGIN),
        Desktop::Hyprland => has(hyprland_config()?, HYPR_MARK),
        Desktop::Gnome => Ok(all_gnome_paths()?
            .iter()
            .any(|path| path.starts_with(GNOME_PREFIX))),
        Desktop::Kde | Desktop::Windows | Desktop::Other => Ok(false),
    }
}

fn niri_config() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("NIRI_CONFIG") {
        return Ok(path.into());
    }
    let root = dirs::config_dir().context("Missing configuration directory")?;
    Ok(root.join("niri/config.kdl"))
}

fn apply_niri(bindings: &[Binding], state: &Path, remove: bool) -> Result<String> {
    let main = niri_config()?;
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
        for combo in render_all(&hotkey.combo, Desktop::Niri)? {
            binds.push_str(&format!("    {combo} repeat=false {{ spawn {spawn}; }}\n"));
        }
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
        format!("Added {} to niri", count(bindings.len(), "hotkey"))
    })
}

fn hyprland_binds(bindings: &[Binding]) -> Result<String> {
    let mut binds = String::from("# Managed by veyveytool: global hotkeys\n");
    for hotkey in bindings {
        // A single # starts a comment, also in quotes.
        let run = hotkey.shell_line().replace('#', "##");
        for combo in render_all(&hotkey.combo, Desktop::Hyprland)? {
            binds.push_str(&format!("bind = {combo}, exec, {run}\n"));
        }
    }
    Ok(binds)
}

fn hyprland_config() -> Result<PathBuf> {
    let root = dirs::config_dir().context("Missing configuration directory")?;
    Ok(root.join("hypr/hyprland.conf"))
}

fn apply_hyprland(bindings: &[Binding], remove: bool, state: &Path) -> Result<String> {
    let main = hyprland_config()?;
    let managed = main.with_file_name("veyveytool.conf");
    let original = fs::read_to_string(&main).with_context(|| format!("Read {}", main.display()))?;
    let base: String = original
        .lines()
        .filter(|line| !line.trim_end().ends_with(HYPR_MARK))
        .map(|line| format!("{line}\n"))
        .collect();
    if remove {
        backup_once(state, &main, &original)?;
        atomic_write(&main, &base)?;
        let _ = fs::remove_file(&managed);
    } else {
        atomic_write(&managed, &hyprland_binds(bindings)?)?;
        backup_once(state, &main, &original)?;
        let managed = managed.to_str().context("Path is not UTF-8")?;
        let source = format!("source = {} {HYPR_MARK}", managed.replace('#', "##"));
        atomic_write(&main, &format!("{base}{source}\n"))?;
    }
    let reload = Command::new("hyprctl").arg("reload").status();
    ensure!(
        reload.is_ok_and(|status| status.success()),
        "Hyprland's configuration was changed, but hyprctl reload failed; reload Hyprland yourself"
    );
    Ok(if remove {
        "Removed veyveytool hotkeys from Hyprland".into()
    } else {
        format!(
            "Added {} to Hyprland and reloaded it",
            count(bindings.len(), "hotkey")
        )
    })
}

/// Where GNOME keeps the user's own shortcuts, without those we made.
fn gnome_paths() -> Result<Vec<String>> {
    let mut paths = all_gnome_paths()?;
    paths.retain(|path| !path.starts_with(GNOME_PREFIX));
    Ok(paths)
}

fn all_gnome_paths() -> Result<Vec<String>> {
    let output = Command::new("gsettings")
        .args(["get", GNOME_SCHEMA, "custom-keybindings"])
        .output()
        .context("Run gsettings")?;
    ensure!(
        output.status.success(),
        "gsettings could not read custom shortcuts"
    );
    let current = String::from_utf8_lossy(&output.stdout);
    Ok(current
        .trim()
        .trim_start_matches("@as")
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .split(',')
        .map(|p| p.trim().trim_matches('\'').to_owned())
        .filter(|p| !p.is_empty())
        .collect())
}

fn apply_gnome(bindings: &[Binding], remove: bool) -> Result<String> {
    let schema = GNOME_SCHEMA;
    let mut paths = gnome_paths()?;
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
        return Ok("Hotkeys are paused; click Turn on to enable them again".into());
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

/// The launcher whose shortcut KDE binds.
fn kde_launcher(hotkey: &Binding) -> Result<String> {
    let program = hotkey.program.to_string_lossy();
    let arguments = hotkey.args.iter().map(String::as_str);
    let exec = veyveytool_desktop_entry::exec(std::iter::once(&*program).chain(arguments))?;
    for value in [&hotkey.label, &hotkey.combo] {
        ensure!(
            !value.contains(char::is_control),
            "A launcher can't be named {value:?}"
        );
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=veyveytool: {}\nExec={exec}\nIcon=veyveytool\nNoDisplay=false\nX-KDE-Shortcuts={}\n",
        hotkey.label.replace('\\', r"\\"),
        hotkey.combo.replace('\\', r"\\"),
    ))
}

/// The launchers in `dir` that [`apply_kde`] made, which numbers them.
fn kde_launchers(dir: &Path) -> Result<Vec<PathBuf>> {
    let unreadable = || format!("Can't read {}", dir.display());
    let entries = match fs::read_dir(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.with_context(unreadable)?,
    };
    let mut launchers = Vec::new();
    for entry in entries {
        let entry = entry.with_context(unreadable)?;
        let name = entry.file_name();
        let number = name
            .to_str()
            .and_then(|name| name.strip_prefix("veyveytool-hotkey-"))
            .and_then(|name| name.strip_suffix(".desktop"));
        if number.is_some_and(|number| {
            number
                .parse::<usize>()
                .is_ok_and(|n| n.to_string() == number)
        }) {
            launchers.push(entry.path());
        }
    }
    Ok(launchers)
}

fn apply_kde(bindings: &[Binding], remove: bool) -> Result<String> {
    // Before anything is removed, as one of them may be impossible.
    let entries = bindings
        .iter()
        .map(kde_launcher)
        .collect::<Result<Vec<_>>>()?;
    let dir = dirs::data_dir()
        .context("Missing data directory")?
        .join("applications");
    for launcher in kde_launchers(&dir)? {
        fs::remove_file(&launcher)
            .with_context(|| format!("Can't remove {}", launcher.display()))?;
    }
    if remove {
        return Ok("Removed veyveytool hotkey launchers".into());
    }
    for (index, entry) in entries.iter().enumerate() {
        let file = dir.join(format!("veyveytool-hotkey-{index}.desktop"));
        atomic_write(&file, entry)?;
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
    veyveytool_programs::quiet(program)
        .args(args)
        .spawn()
        .with_context(|| format!("Open {program}"))?;
    Ok(())
}

/// When the hotkeys of [`listen`] run and who gets their keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// Only while the game given to [`set_game`] has the focus, if there's one.
    pub only_in_game: bool,
    /// The program with the focus gets the keys as well.
    pub share: bool,
}

/// Windows' virtual key of a combination and the modifiers for it, as in
/// [`matcher`].
pub fn windows_key(combo: &str) -> Result<(u32, u8)> {
    let rendered = render_combo(combo, Desktop::Windows)?;
    let mut names: Vec<&str> = rendered.split('+').collect();
    let key = names.pop().context("Empty combination")?;
    let mods = names.iter().fold(0u8, |mods, name| {
        mods | match *name {
            "CTRL" => matcher::CTRL,
            "ALT" => matcher::ALT,
            "SHIFT" => matcher::SHIFT,
            _ => matcher::WIN,
        }
    });
    let vk =
        matcher::vk_from_name(key).with_context(|| format!("No Windows key code for {key}"))?;
    Ok((vk, mods))
}

/// Process-wide hotkeys captured with a low-level keyboard hook
/// (`WH_KEYBOARD_LL`). Unlike `RegisterHotKey`, the hook sees keys before games
/// that read raw input, so bindings keep working in borderless or exclusive
/// fullscreen. Matching keys are swallowed so the game does not also see them,
/// unless they're shared.
///
/// One hook is installed for the life of the process; each call swaps the
/// table it matches against. Each fired binding sends its index into `combos`
/// on the returned channel. Dropping the [`Listener`] (or calling `listen`
/// again) retires the previous table and channel. Duplicate combinations are
/// allowed; the first one wins.
#[cfg(windows)]
pub fn listen(
    combos: &[String],
    rules: Rules,
) -> Result<(Listener, std::sync::mpsc::Receiver<usize>)> {
    let mut table = Vec::with_capacity(combos.len());
    for (index, combo) in combos.iter().enumerate() {
        let (vk, mods) = windows_key(combo)?;
        table.push(win::Entry { vk, mods, index });
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let generation = win::install(table, rules, sender)?;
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
/// Capture raw Windows key combinations directly from the low-level hook while
/// the app is foreground (handles Numpad, Pause, ScrollLock and Win+*).
#[cfg(windows)]
pub use win::start_recording;

/// The process of the game that's attached, 0 for none.
static GAME: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The game whose window has to have the focus, where that matters.
pub fn set_game(pid: Option<u32>) {
    GAME.store(pid.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
}

pub mod matcher;
mod taken;
pub use taken::{Taken, taken};

#[cfg(windows)]
mod win;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
pub use x11::{Listener, listen as listen_alone};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_kde_launchers_are_found() {
        let dir = tempfile::tempdir().unwrap();
        assert!(kde_launchers(&dir.path().join("none")).unwrap().is_empty());
        let ours = dir.path().join("veyveytool-hotkey-12.desktop");
        fs::write(&ours, "").unwrap();
        for other in [
            "mine.desktop",
            "1.desktop.bak",
            "2",
            ".desktop",
            "+3.desktop",
        ] {
            fs::write(dir.path().join(format!("veyveytool-hotkey-{other}")), "").unwrap();
        }
        assert_eq!(kde_launchers(dir.path()).unwrap(), [ours]);
    }

    #[test]
    fn right_shift_and_right_ctrl_can_be_pressed_alone() {
        assert_eq!(combination("rshift").unwrap().as_deref(), Some("RShift"));
        assert!(is_alone("RCtrl") && !is_alone("Ctrl+K"));
        assert!(combination("Shift").is_err());
        assert!(combination("Ctrl+RShift").is_err());
        assert_eq!(render_combo("RShift", Desktop::Windows).unwrap(), "RSHIFT");
        assert!(render_combo("RShift", Desktop::Niri).is_err());
    }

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
        assert_eq!(
            combination(&from_keystroke("!", true, false, false, false).unwrap())
                .unwrap()
                .as_deref(),
            Some("Ctrl+Shift+1")
        );
        assert_eq!(
            combination(&from_keystroke("+", true, false, false, false).unwrap())
                .unwrap()
                .as_deref(),
            Some("Ctrl+Shift+Equal")
        );
        assert_eq!(combination("numpad5").unwrap().as_deref(), Some("Num5"));
        assert_eq!(combination("kp_add").unwrap().as_deref(), Some("NumAdd"));
        assert_eq!(
            combination("scroll_lock").unwrap().as_deref(),
            Some("ScrollLock")
        );
        assert!(from_keystroke("shift", false, false, true, false).is_none());
        assert!(render_combo("", Desktop::Niri).is_err());
        assert!(combination("K").is_err());
    }

    #[test]
    fn keypad_numbers_work_without_num_lock_and_can_be_recorded() {
        assert_eq!(
            render_all("Ctrl+Num1", Desktop::Niri).unwrap(),
            ["Ctrl+KP_1", "Ctrl+KP_End"]
        );
        assert_eq!(
            render_all("NumDecimal", Desktop::Hyprland).unwrap(),
            [", KP_Decimal", ", KP_Delete", ", KP_Separator"]
        );
        assert_eq!(render_all("NumAdd", Desktop::Niri).unwrap(), ["KP_Add"]);
        assert_eq!(render_all("Alt+K", Desktop::Niri).unwrap(), ["Alt+K"]);

        let recorded = |key, ctrl| {
            let text = from_keystroke(key, ctrl, false, false, false).unwrap();
            combination(&text).unwrap().unwrap()
        };
        assert_eq!(recorded("1", false), "Num1");
        assert_eq!(recorded("1", true), "Ctrl+1");
        assert_eq!(recorded("add", false), "NumAdd");
        assert_eq!(recorded("separator", false), "NumDecimal");
    }

    #[test]
    fn kde_launchers_quote_like_desktop_entries() {
        let mut binding = Binding {
            combo: "Ctrl+F1".into(),
            label: "Warp".into(),
            program: "/home/my files/veyveytool".into(),
            args: vec!["run".into(), "it's 50%".into()],
        };
        let entry = kde_launcher(&binding).unwrap();
        assert!(entry.contains("\nExec=\"/home/my files/veyveytool\" run \"it's 50%%\"\n"));
        assert!(entry.ends_with("\nX-KDE-Shortcuts=Ctrl+F1\n"));
        binding.label = "Warp\nHidden=true".into();
        assert!(kde_launcher(&binding).is_err());
    }

    #[test]
    fn a_comment_sign_stays_in_a_hyprland_command() {
        let binding = Binding {
            combo: "Ctrl+F1".into(),
            label: "Load".into(),
            program: "/opt/veyveytool".into(),
            args: vec!["Boss #2".into()],
        };
        let binds = hyprland_binds(&[binding]).unwrap();
        assert!(
            binds.ends_with("exec, /opt/veyveytool 'Boss ##2'\n"),
            "{binds}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_config_stays_linked_and_readable() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let (dotfiles, link) = (dir.path().join("dotfiles"), dir.path().join("hypr.conf"));
        fs::create_dir(&dotfiles).unwrap();
        let real = dotfiles.join("hypr.conf");
        fs::write(&real, "old").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o644)).unwrap();
        symlink(&real, &link).unwrap();
        atomic_write(&link, "new").unwrap();
        assert!(link.symlink_metadata().unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "new");
        assert_eq!(real.metadata().unwrap().permissions().mode() & 0o777, 0o644);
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
