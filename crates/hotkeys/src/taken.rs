//! Which combinations already do something else on the desktop.

use crate::{Binding, Desktop, combination, xkb_keys};
use anyhow::{Context, Result};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const SUPER: u8 = 8;

/// Files that include each other end here.
const DEPTH: usize = 8;

/// A combination of ours that isn't free.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub combo: String,
    /// Who has it, and what it does there if that's known.
    pub by: String,
}

/// A key with its modifiers, in one spelling for every desktop.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Press {
    held: u8,
    key: String,
}

impl Press {
    fn new(held: u8, key: &str) -> Self {
        let key = match key.to_ascii_lowercase().as_str() {
            "prior" => "page_up".into(),
            "next" => "page_down".into(),
            "kp_page_up" => "kp_prior".into(),
            "kp_page_down" => "kp_next".into(),
            key => key.to_owned(),
        };
        Self { held, key }
    }

    /// `Mod+Shift+Q`, as niri and we write it.
    fn parse(text: &str, mod_key: u8) -> Option<Self> {
        let mut parts = text.split('+').map(str::trim);
        let key = parts.next_back()?;
        let mut held = 0;
        for part in parts {
            held |= match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => CTRL,
                "alt" => ALT,
                "shift" => SHIFT,
                "super" | "win" => SUPER,
                "mod" => mod_key,
                _ => return None,
            };
        }
        Some(Self::new(held, key))
    }

    /// Every way the desktop may see one of our combinations.
    fn of(combo: &str) -> Vec<Self> {
        let Some(combo) = combination(combo).ok().flatten() else {
            return Vec::new();
        };
        let (held, key) = combo.rsplit_once('+').unwrap_or(("", &combo));
        let held = Self::parse(&format!("{held}+x"), SUPER).map_or(0, |press| press.held);
        (xkb_keys(key).iter())
            .map(|key| Self::new(held, key))
            .collect()
    }
}

type Uses = HashMap<Press, String>;

/// Which of `bindings` do something else on `desktop` as well, or only that.
/// `state` is the directory [`apply`](crate::apply) was given.
pub fn taken(desktop: Desktop, bindings: &[Binding], state: &Path) -> Result<Vec<Taken>> {
    if bindings.is_empty() {
        return Ok(Vec::new());
    }
    let uses = match desktop {
        Desktop::Niri => {
            let managed = state.join("hotkeys-niri.kdl");
            niri(&crate::niri_config()?, &managed)
        }
        Desktop::Hyprland => hyprland(&run("hyprctl", &["binds", "-j"])?, bindings)?,
        Desktop::Gnome => gnome()?,
        Desktop::Windows => return windows(bindings),
        // KDE asks about clashes itself.
        Desktop::Kde | Desktop::Other => return Ok(Vec::new()),
    };
    Ok(clashes(bindings, &uses, desktop.label()))
}

fn clashes(bindings: &[Binding], uses: &Uses, desktop: &str) -> Vec<Taken> {
    (bindings.iter())
        .filter_map(|binding| {
            let press = Press::of(&binding.combo);
            let what = press.iter().find_map(|press| uses.get(press))?;
            Some(Taken {
                combo: binding.combo.clone(),
                by: match what.is_empty() {
                    true => desktop.to_owned(),
                    false => format!("{desktop}: {what}"),
                },
            })
        })
        .collect()
}

#[cfg(windows)]
fn windows(bindings: &[Binding]) -> Result<Vec<Taken>> {
    let mut taken = Vec::new();
    for binding in bindings {
        let (vk, held) = crate::windows_key(&binding.combo)?;
        if crate::win::is_registered(vk, held) {
            taken.push(Taken {
                combo: binding.combo.clone(),
                by: "another program".into(),
            });
        }
    }
    Ok(taken)
}

#[cfg(not(windows))]
fn windows(_: &[Binding]) -> Result<Vec<Taken>> {
    Ok(Vec::new())
}

fn run(program: &str, args: &[&str]) -> Result<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("Run {program}"))?;
    anyhow::ensure!(output.status.success(), "{program} failed");
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Short enough to stand beside a key.
fn short(text: &str) -> String {
    const MOST: usize = 40;
    match text.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

/// What the user's niri configuration binds, without our own file.
fn niri(main: &Path, managed: &Path) -> Uses {
    let mut nodes = Vec::new();
    collect(main, managed, DEPTH, &mut nodes);
    let mod_key = (nodes.iter())
        .filter(|node| node.name() == "input")
        .flat_map(|node| &node.children)
        .rfind(|node| node.name() == "mod-key")
        .and_then(|node| Press::parse(&format!("{}+x", node.words.get(1)?), SUPER))
        .map_or(SUPER, |press| press.held);
    let mut uses = Uses::new();
    let binds = nodes.iter().filter(|node| node.name() == "binds");
    for bind in binds.flat_map(|node| &node.children) {
        let title = (bind.words.iter())
            .find_map(|word| word.strip_prefix("hotkey-overlay-title="))
            .filter(|title| *title != "null");
        let what = title.map_or_else(
            || {
                let action = bind.children.first();
                action.map_or_else(String::new, |action| action.words.join(" "))
            },
            ToOwned::to_owned,
        );
        if let Some(press) = Press::parse(bind.name(), mod_key) {
            uses.insert(press, short(&what));
        }
    }
    uses
}

/// The nodes of a file with those of the files it includes. One that can't be
/// read is niri's to complain about.
fn collect(path: &Path, managed: &Path, depth: usize, nodes: &mut Vec<Node>) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    for node in kdl(&text) {
        if node.name() != "include" {
            nodes.push(node);
            continue;
        }
        let included = node.words.iter().skip(1).find(|word| !word.contains('='));
        let Some(included) = included.map(|to| from_config(path, to)) else {
            continue;
        };
        if included != managed && depth > 0 {
            collect(&included, managed, depth - 1, nodes);
        }
    }
}

/// A path as a configuration file at `file` means it.
fn from_config(file: &Path, path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    file.parent().unwrap_or(Path::new("")).join(path)
}

/// One node of a KDL document, as far as needed here.
#[derive(Debug, Default, PartialEq)]
struct Node {
    /// Its name, its arguments, and its properties as `name=value`.
    words: Vec<String>,
    children: Vec<Self>,
}

impl Node {
    fn name(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }
}

fn kdl(text: &str) -> Vec<Node> {
    let mut reader = Reader {
        text: text.chars().collect(),
        at: 0,
    };
    let mut nodes = Vec::new();
    while reader.at < reader.text.len() {
        nodes.extend(reader.nodes());
    }
    nodes
}

struct Reader {
    text: Vec<char>,
    at: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn eat(&mut self, what: &str) -> bool {
        let is_here = (what.chars().enumerate())
            .all(|(offset, c)| self.text.get(self.at + offset) == Some(&c));
        if is_here {
            self.at += what.chars().count();
        }
        is_here
    }

    /// Up to the end of the line, which stays.
    fn skip_line(&mut self) {
        while self.peek().is_some_and(|c| c != '\n') {
            self.at += 1;
        }
    }

    /// Spaces and comments, and the end of a line only after a `\`.
    fn skip_blank(&mut self) {
        loop {
            if self.eat("//") {
                self.skip_line();
            } else if self.eat("/*") {
                while self.at < self.text.len() && !self.eat("*/") {
                    self.at += 1;
                }
            } else if self.eat("\\") {
                self.skip_line();
                self.at += 1;
            } else if self.peek().is_some_and(|c| c.is_whitespace() && c != '\n') {
                self.at += 1;
            } else {
                return;
            }
        }
    }

    /// Everything up to the end or a `}`.
    fn nodes(&mut self) -> Vec<Node> {
        let mut nodes = Vec::new();
        loop {
            self.skip_blank();
            match self.peek() {
                None => return nodes,
                Some('}') => {
                    self.at += 1;
                    return nodes;
                }
                Some('\n' | ';') => self.at += 1,
                Some(_) => {
                    let is_off = self.eat("/-");
                    let node = self.node();
                    if !is_off {
                        nodes.push(node);
                    }
                }
            }
        }
    }

    fn node(&mut self) -> Node {
        let mut node = Node::default();
        let mut is_off = false;
        loop {
            self.skip_blank();
            match self.peek() {
                None | Some('\n' | ';' | '}') => return node,
                Some('{') => {
                    self.at += 1;
                    let children = self.nodes();
                    if !std::mem::take(&mut is_off) {
                        node.children = children;
                    }
                }
                Some(_) if self.eat("/-") => is_off = true,
                Some(_) => {
                    let word = self.word();
                    if !std::mem::take(&mut is_off) {
                        node.words.push(word);
                    }
                }
            }
        }
    }

    fn word(&mut self) -> String {
        let mut word = String::new();
        while let Some(c) = self.peek() {
            let starts = word.is_empty() || word.ends_with('=');
            if c == '"' {
                self.at += 1;
                self.quoted(&mut word);
            } else if c == 'r' && starts && self.raw(&mut word) {
            } else if c.is_whitespace() || matches!(c, '{' | '}' | ';') {
                break;
            } else {
                word.push(c);
                self.at += 1;
            }
        }
        word
    }

    fn quoted(&mut self, word: &mut String) {
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                '"' => return,
                '\\' => {
                    let escaped = self.peek().unwrap_or_default();
                    self.at += 1;
                    word.push(match escaped {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                }
                c => word.push(c),
            }
        }
    }

    /// `r"…"` or `r#"…"#`.
    fn raw(&mut self, word: &mut String) -> bool {
        let hashes = (self.text[self.at + 1..].iter())
            .take_while(|c| **c == '#')
            .count();
        let start = self.at + 1 + hashes;
        if self.text.get(start) != Some(&'"') {
            return false;
        }
        self.at = start + 1;
        let end = format!("\"{}", "#".repeat(hashes));
        while self.at < self.text.len() && !self.eat(&end) {
            word.push(self.text[self.at]);
            self.at += 1;
        }
        true
    }
}

/// What `hyprctl binds -j` lists, without the bindings we made.
fn hyprland(json: &str, own: &[Binding]) -> Result<Uses> {
    let binds: Vec<serde_json::Value> = serde_json::from_str(json)?;
    let own: Vec<_> = own.iter().map(Binding::shell_line).collect();
    let mut uses = Uses::new();
    for bind in &binds {
        let text = |name: &str| bind[name].as_str().unwrap_or_default().trim();
        // Those of a submap only count while that's on.
        if !text("submap").is_empty() || own.iter().any(|own| own == text("arg")) {
            continue;
        }
        let mask = bind["modmask"].as_u64().unwrap_or(0);
        let held = [(1, SHIFT), (4, CTRL), (8, ALT), (64, SUPER)];
        let held = (held.into_iter())
            .filter(|(bit, _)| mask & bit != 0)
            .fold(0, |held, (_, key)| held | key);
        let what = match text("description") {
            "" => format!("{} {}", text("dispatcher"), text("arg")),
            description => description.to_owned(),
        };
        uses.insert(Press::new(held, text("key")), short(what.trim()));
    }
    Ok(uses)
}

fn gnome() -> Result<Uses> {
    let mut text = String::new();
    for schema in [
        "org.gnome.desktop.wm.keybindings",
        "org.gnome.mutter.keybindings",
        "org.gnome.shell.keybindings",
        "org.gnome.settings-daemon.plugins.media-keys",
    ] {
        // Not every version has all of them.
        text += &run("gsettings", &["list-recursively", schema]).unwrap_or_default();
    }
    let mut uses = gnome_keys(&text);
    for path in crate::gnome_paths()? {
        let schema = format!("{}.custom-keybinding:{path}", crate::GNOME_SCHEMA);
        let get = |key| run("gsettings", &["get", &schema, key]).unwrap_or_default();
        let name = get("name").trim().trim_matches('\'').to_owned();
        let keys = get("binding");
        uses.extend(accelerators(&keys).map(|press| (press, short(&name))));
    }
    Ok(uses)
}

/// `schema name ['<Super>x', '<Alt>F4']` lines.
fn gnome_keys(text: &str) -> Uses {
    let mut uses = Uses::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, ' ');
        if let (Some(_), Some(name), Some(keys)) = (parts.next(), parts.next(), parts.next()) {
            let name = short(&name.replace('-', " "));
            uses.extend(accelerators(keys).map(|press| (press, name.clone())));
        }
    }
    uses
}

/// The keys between single quotes, like `'<Control><Alt>t'`.
fn accelerators(text: &str) -> impl Iterator<Item = Press> + '_ {
    let quoted = text.split('\'').skip(1).step_by(2);
    quoted.filter_map(|text| {
        let mut held = 0;
        let mut rest = text;
        while let Some((name, after)) = rest.strip_prefix('<').and_then(|t| t.split_once('>')) {
            held |= match name.to_ascii_lowercase().as_str() {
                "control" | "ctrl" | "primary" => CTRL,
                "alt" | "mod1" => ALT,
                "shift" => SHIFT,
                "super" | "mod4" => SUPER,
                _ => return None,
            };
            rest = after;
        }
        (!rest.is_empty()).then(|| Press::new(held, rest))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bindings(combos: &[&str]) -> Vec<Binding> {
        let binding = |combo: &&str| Binding {
            combo: (*combo).into(),
            label: "Hit".into(),
            program: "/opt/veyveytool".into(),
            args: vec!["hits".into(), "add".into()],
        };
        combos.iter().map(binding).collect()
    }

    fn told(uses: &Uses, combos: &[&str], desktop: &str) -> Vec<(String, String)> {
        (clashes(&bindings(combos), uses, desktop).into_iter())
            .map(|taken| (taken.combo, taken.by))
            .collect()
    }

    #[test]
    fn niri_keys_are_found_in_every_file_but_ours() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = folder.path().join(name);
            fs::write(&path, text).unwrap();
            path
        };
        let managed = write("ours.kdl", "binds { F9 { spawn \"veyveytool\"; }\n }");
        let main = write(
            "config.kdl",
            &format!(
                r##"include "{}"
                include "more.kdl"; include optional=true "none.kdl"
                input {{ keyboard {{ xkb {{ layout "de"; }}; }}
                    /* mod-key "Alt" */ }}
                binds {{
                    // F10 {{ quit; }}
                    /-F11 {{ quit; }}
                    Mod+Shift+Q repeat=false {{ close-window; }}
                    F9 hotkey-overlay-title="Lock {{ now }}" {{ spawn "lock"; }}
                    Ctrl+Page_Up {{ focus-workspace-up; }}
                    KP_End {{ spawn r#"say "one""# \
                        "loud"; }}
                }}"##,
                managed.display()
            ),
        );
        write("more.kdl", "binds { Alt+Prior { /-spawn; toggle; } }");
        let uses = niri(&main, &managed);
        let told = |combos: &[&str]| told(&uses, combos, "niri");
        assert_eq!(
            told(&["Shift+Super+Q", "F9", "Num1"]),
            [
                ("Shift+Super+Q".into(), "niri: close-window".into()),
                ("F9".into(), "niri: Lock { now }".into()),
                ("Num1".into(), "niri: spawn say \"one\" loud".into()),
            ]
        );
        assert_eq!(told(&["Ctrl+PageUp"])[0].1, "niri: focus-workspace-up");
        assert_eq!(told(&["Alt+PageUp"])[0].1, "niri: toggle");
        assert!(told(&["F10", "F11", "Num2", "Super+Q", "Ctrl+F9"]).is_empty());

        let alt = write(
            "alt.kdl",
            "input { mod-key \"Alt\"; }\nbinds { Mod+K { quit; } }",
        );
        assert_eq!(
            clashes(&bindings(&["Alt+K"]), &niri(&alt, &managed), "niri").len(),
            1
        );
        // Neither a circle nor half a file keeps it from ending.
        let circle = write("circle.kdl", "include \"circle.kdl\"\nbinds { F1 { quit");
        assert_eq!(niri(&circle, &managed).len(), 1);
        assert!(kdl("} } {").iter().all(|node| node.children.is_empty()));
    }

    #[test]
    fn hyprland_and_gnome_keys_are_found() {
        let json = r#"[
          {"modmask": 64, "submap": "", "key": "F9", "dispatcher": "exec", "arg": "kitty", "description": ""},
          {"modmask": 5, "submap": "", "key": "k", "dispatcher": "exec", "arg": "x", "description": "Lock"},
          {"modmask": 0, "submap": "resize", "key": "F1", "dispatcher": "exec", "arg": "x"},
          {"modmask": 0, "submap": "", "key": "F2", "dispatcher": "exec", "arg": "/opt/veyveytool hits add"}
        ]"#;
        let uses = hyprland(json, &bindings(&["F2"])).unwrap();
        let combos = ["Super+F9", "Ctrl+Shift+K", "F1", "F2", "F9"];
        assert_eq!(
            told(&uses, &combos, "Hyprland"),
            [
                ("Super+F9".into(), "Hyprland: exec kitty".into()),
                ("Ctrl+Shift+K".into(), "Hyprland: Lock".into())
            ]
        );

        let uses = gnome_keys(
            "org.gnome.desktop.wm.keybindings switch-windows ['<Alt>Tab', '<Primary><Alt>F6']\n\
             org.gnome.shell.keybindings focus-active-notification @as []",
        );
        assert_eq!(
            told(&uses, &["Ctrl+Alt+F6", "F6"], "GNOME"),
            [("Ctrl+Alt+F6".into(), "GNOME: switch windows".into())]
        );
    }
}
