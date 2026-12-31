//! The hotkeys, starting options, loadouts, sets of graces and positions that
//! other practice tools for the Souls games saved on this computer. Their files are only ever read.
mod actions;
mod dotnet;
mod game_overlay;
mod hotkey_lines;
mod key;
mod settings;

use anyhow::{Context, Result, ensure};
pub use key::Key;
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    TarnishedTool,
    SilkySouls,
    SilkySouls2,
    SilkySouls3,
    /// EldenRingTool by kh0nsu.
    ErTool,
    Ds3Tool,
    /// johndisandonato's tool for Elden Ring.
    EldenRing,
    /// johndisandonato's tool for Dark Souls III.
    DarkSouls3,
    /// DS2S META.
    Meta,
    /// DSR-Gadget.
    Gadget,
}

impl Tool {
    pub const ALL: [Self; 10] = [
        Self::TarnishedTool,
        Self::SilkySouls,
        Self::SilkySouls2,
        Self::SilkySouls3,
        Self::ErTool,
        Self::Ds3Tool,
        Self::EldenRing,
        Self::DarkSouls3,
        Self::Meta,
        Self::Gadget,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::TarnishedTool => "tarnished-tool",
            Self::SilkySouls => "silky-souls",
            Self::SilkySouls2 => "silky-souls-2",
            Self::SilkySouls3 => "silky-souls-3",
            Self::ErTool => "er-tool",
            Self::Ds3Tool => "ds3-tool",
            Self::EldenRing => "er-practice-tool",
            Self::DarkSouls3 => "ds3-practice-tool",
            Self::Meta => "ds2s-meta",
            Self::Gadget => "dsr-gadget",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::TarnishedTool => "TarnishedTool",
            Self::SilkySouls => "SilkySouls",
            Self::SilkySouls2 => "SilkySouls2",
            Self::SilkySouls3 => "SilkySouls3",
            Self::ErTool => "ERTool",
            Self::Ds3Tool => "DS3Tool",
            Self::EldenRing => "Elden Ring Practice Tool",
            Self::DarkSouls3 => "Dark Souls III Practice Tool",
            Self::Meta => "DS2S META",
            Self::Gadget => "DSR-Gadget",
        }
    }

    /// The id of the game it's for.
    pub fn game(self) -> &'static str {
        match self {
            Self::SilkySouls | Self::Gadget => "dark-souls-1",
            Self::SilkySouls2 | Self::Meta => "dark-souls-2",
            Self::SilkySouls3 | Self::Ds3Tool | Self::DarkSouls3 => "dark-souls-3",
            Self::TarnishedTool | Self::ErTool | Self::EldenRing => "elden-ring",
        }
    }

    /// Where it keeps its settings: the folder in the app data, unless it
    /// keeps them beside itself, and the file.
    fn file(self) -> (&'static str, &'static str) {
        match self {
            Self::TarnishedTool => ("TarnishedTool", "settings.txt"),
            Self::SilkySouls => ("SilkySouls", "settings.txt"),
            Self::SilkySouls2 => ("SilkySouls2", "settings.txt"),
            // Lines like the others', whatever it's called.
            Self::SilkySouls3 => ("SilkySouls3", "settings.json"),
            Self::ErTool => ("ERTool", "ertool_hotkeys.txt"),
            Self::Ds3Tool => ("DS3Tool", "ds3tool_hotkeys.txt"),
            Self::EldenRing => ("", "jdsd_er_practice_tool.toml"),
            Self::DarkSouls3 => ("", "jdsd_dsiii_practice_tool.toml"),
            Self::Meta | Self::Gadget => ("", "user.config"),
        }
    }

    /// The files beside its settings that have presets.
    fn preset_files(self) -> &'static [(&'static str, Kind)] {
        match self {
            Self::TarnishedTool => &[
                ("CustomLoadouts.json", Kind::Loadouts),
                ("GracePresets.json", Kind::Graces),
                ("CustomWarps.json", Kind::Positions),
            ],
            Self::SilkySouls2 | Self::SilkySouls3 => &[
                ("CustomLoadouts.csv", Kind::Loadouts),
                ("CustomWarps.json", Kind::Positions),
            ],
            Self::ErTool => &[
                ("builds.txt", Kind::Loadouts),
                ("grace_profiles.txt", Kind::Graces),
                ("saved_positions.txt", Kind::Positions),
            ],
            _ => &[],
        }
    }

    /// The tool that has presets in a file of this name. Some share it.
    fn of_presets(path: &Path) -> Option<(Self, Kind)> {
        let name = path.file_name()?.to_str()?;
        let known = Self::ALL.into_iter().filter_map(|tool| {
            let mut files = tool.preset_files().iter();
            let (_, kind) = files.find(|(file, _)| file.eq_ignore_ascii_case(name))?;
            Some((tool, *kind))
        });
        let known: Vec<_> = known.collect();
        if let [one] = known[..] {
            return Some(one);
        }
        let folder = path.parent()?.file_name()?.to_str()?;
        let is_its = |(tool, _): &(Self, Kind)| tool.file().0.eq_ignore_ascii_case(folder);
        known.into_iter().find(is_its)
    }

    fn is_dotnet(self) -> bool {
        matches!(self, Self::Meta | Self::Gadget)
    }

    /// The tool a file belongs to.
    fn of(path: &Path, text: &str) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_lowercase();
        let folder = path.parent().and_then(Path::file_name);
        let folder = folder.and_then(|folder| folder.to_str()).unwrap_or("");
        if name == "user.config" {
            return dotnet::tool(text);
        }
        let alike: Vec<_> = (Self::ALL.into_iter())
            .filter(|tool| !tool.is_dotnet() && tool.file().1 == name)
            .collect();
        let by_folder = |tool: &&Self| tool.file().0.eq_ignore_ascii_case(folder);
        match &alike[..] {
            [] => None,
            [tool] if !tool.file().0.starts_with("Silky") => Some(*tool),
            _ => (alike.iter().find(by_folder).copied()).or_else(|| settings::tool(text)),
        }
    }
}

/// Something a key does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub key: Key,
    pub command: &'static str,
    /// Set where the command needs one.
    pub value: Option<&'static str>,
}

/// Something that is on from the start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    /// The name of the option when attaching.
    pub option: &'static str,
    /// A number, or `on`.
    pub value: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Items that are spawned together.
    Loadouts,
    /// Graces that are unlocked together.
    Graces,
    /// Positions to come back to.
    Positions,
}

/// A file of presets, in the tool's own format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presets {
    pub kind: Kind,
    pub text: String,
}

/// What a tool has that veyveytool can take over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub tool: Tool,
    /// The file it's from.
    pub at: PathBuf,
    pub bindings: Vec<Binding>,
    pub starts: Vec<Start>,
    /// The values that stay over the game, by veyveytool's names.
    pub shown: Vec<&'static str>,
    pub presets: Vec<Presets>,
    /// What there's no counterpart for, in words.
    pub left: Vec<String>,
}

impl Found {
    fn new(tool: Tool, at: &Path) -> Self {
        Self {
            tool,
            at: at.into(),
            bindings: Vec::new(),
            starts: Vec::new(),
            shown: Vec::new(),
            presets: Vec::new(),
            left: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.bindings.is_empty()
            && self.starts.is_empty()
            && self.shown.is_empty()
            && self.presets.is_empty()
    }

    /// Reads a file of presets, unless there are none in it.
    fn add_presets(&mut self, path: &Path, kind: Kind) -> Result<()> {
        let text = read_text(path)?;
        if !matches!(text.trim(), "" | "[]" | "{}") {
            self.presets.push(Presets { kind, text });
        }
        Ok(())
    }

    /// `action` in the tool's own words. `key` is how it wrote the key, which
    /// is `None` where no hotkey can be on it.
    fn bind(&mut self, action: &str, key: Option<Key>, spelled: &str) {
        let known = self.tool.actions().iter();
        let Some((_, command, value)) = known.clone().find(|(name, ..)| *name == action) else {
            let key = key.map_or_else(|| spelled.trim().to_owned(), |key| key.to_string());
            return self.leave(format!("{key} for \"{}\"", words(action)));
        };
        let Some(key) = key else {
            return self.leave(format!("{} for \"{}\"", spelled.trim(), words(action)));
        };
        let binding = Binding {
            key,
            command,
            value: (!value.is_empty()).then_some(*value),
        };
        if !self.bindings.contains(&binding) {
            self.bindings.push(binding);
        }
    }

    fn start(&mut self, name: &str, value: &str) {
        let known = self.tool.starts().iter();
        match known.clone().find(|(known, _)| *known == name) {
            Some((_, option)) => self.starts.push(Start {
                option,
                value: value.into(),
            }),
            None => {
                let name = name.strip_prefix("Is").unwrap_or(name);
                let name = name.strip_suffix("Checked").unwrap_or(name);
                self.leave(format!("\"{}\" from the start", words(name)));
            }
        }
    }

    fn show(&mut self, name: &str) {
        let mut known = actions::SHOWN.iter();
        match known.find(|(known, _)| *known == name) {
            Some((_, value)) if self.shown.contains(value) => {}
            Some((_, value)) => self.shown.push(value),
            None => self.leave(format!("\"{}\" over the game", words(name))),
        }
    }

    fn leave(&mut self, line: String) {
        /// Longer lines are no names of this tool's.
        const LONGEST: usize = 80;
        let line: String = (line.chars().filter(|c| !c.is_control()))
            .take(LONGEST)
            .collect();
        if !self.left.contains(&line) {
            self.left.push(line);
        }
    }
}

/// `FasterDeath`, `ONE_HP` and `ik_foot_ray` as words.
fn words(name: &str) -> String {
    /// Written like veyveytool writes them.
    const SHORT: [&str; 7] = ["ai", "dlc", "fp", "fps", "hp", "npc", "rfbs"];
    let mut words = String::new();
    let mut before = ' ';
    let is_shouted = !name.chars().any(char::is_lowercase);
    for c in name.trim().chars() {
        let c = if c == '_' { ' ' } else { c };
        let is_new = c.is_uppercase() && (before.is_lowercase() || before.is_numeric());
        if is_new && !is_shouted {
            words.push(' ');
        }
        match (before, is_shouted) {
            (' ', _) => words.extend(c.to_uppercase()),
            (_, true) => words.extend(c.to_lowercase()),
            _ => words.push(c),
        }
        before = c;
    }
    let words = words.split(' ').map(|word| {
        let lower = word.to_lowercase();
        match SHORT.contains(&&*lower) {
            true => lower.to_uppercase(),
            false => word.into(),
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

/// Where to look.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// `%APPDATA%`, of every Windows there is.
    pub roaming: Vec<PathBuf>,
    /// `%LOCALAPPDATA%`.
    pub local: Vec<PathBuf>,
    /// Folders someone may have unpacked a tool in.
    pub likely: Vec<PathBuf>,
}

/// Everything the tools left on this computer. What can't be read is no
/// reason to hide the others.
pub fn find(places: &Places) -> Vec<Found> {
    let in_app_data = places.roaming.iter().flat_map(|folder| {
        let tools = Tool::ALL
            .into_iter()
            .filter(|tool| !tool.file().0.is_empty());
        tools.flat_map(move |tool| files_in(&folder.join(tool.file().0), tool))
    });
    let dotnet = places.local.iter().flat_map(|folder| dotnet::files(folder));
    let beside = (places.likely.iter()).flat_map(|folder| beside(folder, 2));
    let mut seen = BTreeSet::new();
    (in_app_data.chain(dotnet).chain(beside))
        .filter(|path| path.is_file())
        .filter(|path| seen.insert(path.canonicalize().unwrap_or_else(|_| path.clone())))
        .filter_map(|path| read_file(&path).ok().flatten())
        .fold(Vec::new(), |mut all, found| {
            join(&mut all, found);
            all
        })
}

/// The files a tool may have in its folder, its settings first.
fn files_in(folder: &Path, tool: Tool) -> impl Iterator<Item = PathBuf> + use<> {
    let presets = tool.preset_files().iter().map(|(file, _)| *file);
    let folder = folder.to_path_buf();
    std::iter::once(tool.file().1)
        .chain(presets)
        .map(move |file| folder.join(file))
}

/// What one tool has in one folder is one thing.
fn join(all: &mut Vec<Found>, found: Found) {
    let is_same =
        |other: &&mut Found| other.tool == found.tool && other.at.parent() == found.at.parent();
    let Some(other) = all.iter_mut().find(is_same) else {
        return all.push(found);
    };
    other.bindings.extend(found.bindings);
    other.starts.extend(found.starts);
    other.shown.extend(found.shown);
    other.presets.extend(found.presets);
    other.left.extend(found.left);
}

/// What is in a file or folder someone chose: a tool's settings, its folder,
/// or one with several.
pub fn read(path: &Path) -> Result<Vec<Found>> {
    if path.is_file() {
        return Ok(read_file(path)?.into_iter().collect());
    }
    let app_data = Places {
        roaming: vec![path.into()],
        local: vec![path.into()],
        likely: vec![path.into()],
    };
    let mut found = find(&app_data);
    // The tool's own folder in the app data.
    let is_known = |at: &Path| found.iter().any(|found| found.at == at);
    let mut own: Vec<_> = (Tool::ALL.into_iter())
        .flat_map(|tool| files_in(path, tool))
        .filter(|path| path.is_file() && !is_known(path))
        .collect();
    let mut seen = BTreeSet::new();
    own.retain(|path| seen.insert(path.clone()));
    for path in own {
        if let Some(own) = read_file(&path)? {
            join(&mut found, own);
        }
    }
    Ok(found)
}

/// The files that tools keep beside themselves, this many folders deep.
fn beside(folder: &Path, deep: usize) -> Vec<PathBuf> {
    /// More than anyone unpacks tools in.
    const MOST: usize = 2000;
    let own = |name: &str| {
        let mut tools = Tool::ALL.into_iter();
        // `settings.txt` is anybody's.
        tools.any(|tool| {
            let file = tool.file().1;
            !tool.is_dotnet() && !file.starts_with("settings.") && file.eq_ignore_ascii_case(name)
        })
    };
    let (mut files, mut level) = (Vec::new(), vec![folder.to_path_buf()]);
    let mut looked = 0;
    for _ in 0..=deep {
        let mut next = Vec::new();
        for folder in level {
            looked += 1;
            if looked > MOST {
                return files;
            }
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let name = entry.file_name();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    next.push(entry.path());
                } else if name.to_str().is_some_and(own) {
                    files.push(entry.path());
                }
            }
        }
        next.sort();
        level = next;
    }
    files.sort();
    files
}

/// `None` if it's no tool's, or has nothing for us.
fn read_file(path: &Path) -> Result<Option<Found>> {
    if let Some((tool, kind)) = Tool::of_presets(path) {
        let mut found = Found::new(tool, path);
        found.add_presets(path, kind)?;
        return Ok((!found.is_empty()).then_some(found));
    }
    let text = read_text(path)?;
    let Some(tool) = Tool::of(path, &text) else {
        return Ok(None);
    };
    let mut found = Found::new(tool, path);
    match tool {
        Tool::TarnishedTool | Tool::SilkySouls | Tool::SilkySouls2 | Tool::SilkySouls3 => {
            settings::read(&text, &mut found);
        }
        Tool::ErTool | Tool::Ds3Tool => hotkey_lines::read(&text, &mut found),
        Tool::EldenRing | Tool::DarkSouls3 => game_overlay::read(&text, &mut found)
            .with_context(|| format!("Couldn't read {}", path.display()))?,
        Tool::Meta | Tool::Gadget => dotnet::read(&text, &mut found),
    }
    Ok((!found.is_empty()).then_some(found))
}

fn read_text(path: &Path) -> Result<String> {
    text(path).with_context(|| format!("Couldn't read {}", path.display()))
}

fn text(path: &Path) -> Result<String> {
    /// Far more than any of these files.
    const MOST: u64 = 4 << 20;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MOST + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MOST, "it's too large");
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok(match text.strip_prefix('\u{feff}') {
        Some(text) => text.into(),
        None => text,
    })
}

#[cfg(test)]
mod tests;
