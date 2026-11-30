//! Editable DS1 shortcuts and an explicitly installed Niri configuration include.
use crate::{ds1_practice::Settings, hotkey::SHORTCUTS};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MARKER: &str = "// Managed by veyveytool: DS1 shortcuts\n";
const INCLUDE_BEGIN: &str = "// veyveytool DS1 begin\n";
const INCLUDE_END: &str = "// veyveytool DS1 end\n";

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

pub fn set(
    bindings: &mut BTreeMap<String, String>,
    index: usize,
    input: &str,
    replace: bool,
) -> Result<()> {
    let name = SHORTCUTS.get(index).context("Unknown DS1 shortcut")?.0;
    let combo = combination(input)?;
    if let Some(combo) = &combo {
        let previous = bindings
            .iter()
            .find(|(other, value)| other.as_str() != name && *value == combo)
            .map(|(other, _)| other.clone());
        if let Some(previous) = previous {
            ensure!(
                replace,
                "Already assigned to {previous}. Choose Replace to move this binding"
            );
            bindings.remove(&previous);
        }
    }
    bindings.remove(name);
    if let Some(combo) = combo {
        bindings.insert(name.into(), combo);
    }
    Ok(())
}

fn quote(value: &str) -> Result<String> {
    ensure!(
        !value.chars().any(char::is_control),
        "Configuration paths cannot contain control characters"
    );
    Ok(format!(
        "\"{}\"",
        value.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

pub fn render(settings: &Settings, executable: &Path) -> Result<String> {
    let executable = quote(
        executable
            .to_str()
            .context("Executable path is not UTF-8")?,
    )?;
    let mut output = format!("{MARKER}binds {{\n");
    if settings.global_hotkeys {
        for (name, _) in SHORTCUTS {
            if let Some(value) = settings.hotkeys.get(*name) {
                let combo = combination(value)?.context("Empty saved shortcut")?;
                let argument = gubtool_bindings::commands(gubtool_bindings::Game::DarkSouls1)
                    .get_command(name)
                    .and_then(crate::action::template_value);
                output.push_str(&format!("    {combo} repeat=false allow-inhibiting=false {{ spawn {executable} \"command\" \"shortcut\" \"--game\" \"dsr\" {}{}; }}\n", quote(name)?, argument.map(|value| format!(" \"{value}\"")).unwrap_or_default()));
            }
        }
    }
    output.push_str("}\n");
    if settings.always_on_top {
        output.push_str(
            "window-rule {\n    match app-id=\"^veyveytool$\"\n    open-floating true\n}\n",
        );
    }
    Ok(output)
}

fn paths() -> Result<(PathBuf, PathBuf)> {
    let root = dirs::config_dir().context("Missing configuration directory")?;
    let config = std::env::var_os("NIRI_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("niri/config.kdl"));
    Ok((config, root.join("veyveytool/darksouls1-niri.kdl")))
}

fn atomic_write(path: &Path, content: &str) -> Result<()> {
    let parent = path.parent().context("Missing configuration parent")?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(content.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)
        .with_context(|| format!("Write {}", path.display()))?;
    Ok(())
}

pub fn export(settings: &Settings) -> Result<PathBuf> {
    let (_, managed) = paths()?;
    let managed = managed.with_file_name("darksouls1-niri-export.kdl");
    if managed.exists() {
        ensure!(
            fs::read_to_string(&managed)?.starts_with(MARKER),
            "Refusing to replace an unmanaged file: {}",
            managed.display()
        );
    }
    atomic_write(&managed, &render(settings, &std::env::current_exe()?)?)?;
    Ok(managed)
}

fn without_include(content: &str) -> Result<String> {
    match (content.find(INCLUDE_BEGIN), content.find(INCLUDE_END)) {
        (None, None) => Ok(content.into()),
        (Some(begin), Some(end)) if begin < end => {
            ensure!(
                !content[end + INCLUDE_END.len()..].contains(INCLUDE_BEGIN),
                "Multiple managed includes; inspect Niri configuration"
            );
            Ok(format!(
                "{}{}",
                &content[..begin],
                &content[end + INCLUDE_END.len()..]
            ))
        }
        _ => anyhow::bail!("Incomplete managed include; inspect Niri configuration"),
    }
}

/// Apply only after an explicit UI action; preserve other Niri configuration text.
pub fn apply(settings: &Settings, remove: bool) -> Result<String> {
    ensure!(
        std::env::var_os("NIRI_SOCKET").is_some(),
        "Automatic registration is available in a Niri session. Export bindings for manual desktop configuration"
    );
    let (config, managed) = paths()?;
    let original =
        fs::read_to_string(&config).with_context(|| format!("Read {}", config.display()))?;
    let base = without_include(&original)?;
    if managed.exists() {
        ensure!(
            fs::read_to_string(&managed)?.starts_with(MARKER),
            "Managed shortcut file has been replaced; inspect {}",
            managed.display()
        );
    }
    let parent = config
        .parent()
        .context("Missing Niri configuration parent")?;
    let mut staged_bindings = tempfile::NamedTempFile::new_in(parent)?;
    staged_bindings.write_all(render(settings, &std::env::current_exe()?)?.as_bytes())?;
    let include = |path: &Path| -> Result<String> {
        Ok(format!(
            "{INCLUDE_BEGIN}include {}\n{INCLUDE_END}",
            quote(path.to_str().context("Configuration path is not UTF-8")?)?
        ))
    };
    // Prepending lets the user's existing bindings take precedence on conflicts.
    let candidate = if remove {
        base.clone()
    } else {
        format!("{}{base}", include(staged_bindings.path())?)
    };
    let mut staged_config = tempfile::NamedTempFile::new_in(parent)?;
    staged_config.write_all(candidate.as_bytes())?;
    let output = Command::new("niri")
        .arg("validate")
        .arg("--config")
        .arg(staged_config.path())
        .output()
        .context("Validate Niri configuration")?;
    ensure!(
        output.status.success(),
        "Niri rejected the configuration: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    ensure!(
        fs::read_to_string(&config)? == original,
        "Niri configuration changed during validation. Apply again"
    );
    let backup = managed.with_extension("before-install.kdl");
    if !backup.exists() {
        atomic_write(&backup, &original)?;
    }
    if remove {
        atomic_write(&config, &base)?;
    } else {
        atomic_write(&managed, &render(settings, &std::env::current_exe()?)?)?;
        atomic_write(&config, &format!("{}{base}", include(&managed)?))?;
        float_windows(settings.always_on_top)?;
    }
    Ok(if remove {
        "Removed managed Niri include".into()
    } else {
        format!(
            "Applied {}. Existing compositor bindings take precedence; use a free combination",
            managed.display()
        )
    })
}

fn float_windows(enabled: bool) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Window {
        id: u64,
        pid: Option<u32>,
        app_id: Option<String>,
    }
    let output = Command::new("niri")
        .args(["msg", "--json", "windows"])
        .output()?;
    ensure!(
        output.status.success(),
        "Bindings applied, but reading Niri windows failed"
    );
    let windows: Vec<Window> = serde_json::from_slice(&output.stdout)?;
    for window in windows.into_iter().filter(|window| {
        window.pid == Some(std::process::id()) && window.app_id.as_deref() == Some("veyveytool")
    }) {
        let status = Command::new("niri")
            .args([
                "msg",
                "action",
                if enabled {
                    "move-window-to-floating"
                } else {
                    "move-window-to-tiling"
                },
                "--id",
                &window.id.to_string(),
            ])
            .status()?;
        ensure!(
            status.success(),
            "Bindings applied, but changing window layout failed"
        );
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct FocusedWindow {
    app_id: Option<String>,
    title: Option<String>,
}

pub fn foreground_game() -> Result<bool> {
    ensure!(
        std::env::var_os("NIRI_SOCKET").is_some(),
        "Foreground shortcut dispatch currently requires Niri; use command run for a manually invoked action"
    );
    let mut child = Command::new("niri")
        .args(["msg", "--json", "focused-window"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("Timed out checking the foreground window");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "Could not check the foreground window: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let focused: Option<FocusedWindow> = serde_json::from_slice(&output.stdout)?;
    Ok(focused.is_some_and(|window| {
        window.app_id.as_deref() == Some("steam_app_570940")
            && window
                .title
                .as_deref()
                .is_some_and(|title| title.contains("DARK SOULS") && title.contains("REMASTERED"))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_cancel_duplicate_and_export() {
        assert_eq!(
            combination("shift+ctrl+f2").unwrap().as_deref(),
            Some("Ctrl+Shift+F2")
        );
        assert!(combination("Ctrl+Ctrl+K").is_err());
        assert!(combination("k").is_err());
        let mut settings = Settings::default();
        set(&mut settings.hotkeys, 0, "Ctrl+F2", false).unwrap();
        let original = settings.hotkeys.clone();
        assert!(set(&mut settings.hotkeys, 1, "Ctrl+F2", false).is_err());
        assert_eq!(settings.hotkeys, original);
        set(&mut settings.hotkeys, 1, "Ctrl+F2", true).unwrap();
        assert!(!settings.hotkeys.contains_key(SHORTCUTS[0].0));
        let kdl = render(&settings, Path::new("/tmp/veyveytool")).unwrap();
        assert!(kdl.contains("\"shortcut\" \"--game\" \"dsr\" \"save-position2\""));
        settings.global_hotkeys = false;
        assert!(
            !render(&settings, Path::new("/tmp/app"))
                .unwrap()
                .contains("spawn")
        );
        let text = format!("{INCLUDE_BEGIN}include \"foo\"\n{INCLUDE_END}// user config\n");
        assert_eq!(without_include(&text).unwrap(), "// user config\n");
    }
}
