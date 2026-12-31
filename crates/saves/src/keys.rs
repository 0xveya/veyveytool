//! bawa's key bindings and options, read from bawa's own `config.toml`, so a
//! user's bindings work the same here.
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::{collections::BTreeMap, path::PathBuf, sync::LazyLock};

macro_rules! commands {
    ($($variant:ident $name:literal $label:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Command { $($variant,)* }
        impl Command {
            pub const ALL: &[Self] = &[$(Self::$variant,)*];
            /// The name in bawa's config file.
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)* }
            }
            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => $label,)* }
            }
        }
    };
}

commands! {
    LoadSaveFile "load_save_file" "Load",
    LoadActiveSaveFile "load_active_save_file" "Load the active save again",
    LoadRandomSaveFile "load_random_save_file" "Load a random save",
    MarkSaveFile "mark_save_file" "Make active without loading",
    ImportSaveFile "import_save_file" "Import",
    ImportSaveFileTopLevel "import_save_file_top_level" "Import at the top level",
    ReplaceSaveFile "replace_save_file" "Replace with the game's save",
    Rename "rename" "Rename",
    DeleteFile "delete_file" "Delete",
    CreateFolder "create_folder" "New folder",
    CreateFolderTopLevel "create_folder_top_level" "New folder at the top level",
    MarkEntry "mark_entry" "Mark",
    Reset "reset" "Clear marks",
    MoveEntries "move_entries" "Move marked here",
    MoveEntriesTopLevel "move_entries_top_level" "Move marked to the top level",
    MoveUp "move_up" "Move up",
    MoveDown "move_down" "Move down",
    OnDown "on_down" "Next",
    OnUp "on_up" "Previous",
    OnLeft "on_left" "Close folder",
    OnRight "on_right" "Open folder",
    SelectFirst "select_first" "First",
    SelectLast "select_last" "Last",
    DownDirectory "down_directory" "Next folder",
    UpDirectory "up_directory" "Previous folder",
    JumpToParent "jump_to_parent" "Parent folder",
    OpenAllFolds "open_all_folds" "Open all folders",
    CloseAllFolds "close_all_folds" "Close all folders",
    OpenGameWindow "open_game_window" "Games",
    OpenProfileWindow "open_profile_window" "Profiles",
    EnterSearch "enter_search" "Search",
    RepeatLastSearch "repeat_last_search" "Next match",
    RepeatLastSearchBackward "repeat_last_search_backward" "Previous match",
    OpenFuzzyFinder "open_fuzzy_finder" "Find in this profile",
    OpenFuzzyFinderGlobal "open_fuzzy_finder_global" "Find in every profile",
    ToggleHelp "toggle_help" "Keys",
    Quit "quit" "Quit (bawa only)",
}

/// What bawa has no command for. A key bawa's config binds stays bawa's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extra {
    Filter,
    Tag,
    Field,
    Run,
    Icon,
    Runs,
}

impl Extra {
    pub const ALL: [Self; 6] = [
        Self::Filter,
        Self::Tag,
        Self::Field,
        Self::Run,
        Self::Icon,
        Self::Runs,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Filter => "v",
            Self::Tag => "t",
            Self::Field => "e",
            Self::Run => "u",
            Self::Icon => "b",
            Self::Runs => "o",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Filter => "Filter",
            Self::Tag => "Tag",
            Self::Field => "Set a detail",
            Self::Run => "Add to a run",
            Self::Icon => "Change the icon",
            Self::Runs => "Runs",
        }
    }
}

/// What a key does in bawa's game and profile windows, besides the
/// [`Command`]s that move the selection and search.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowCommand {
    Create,
    Rename,
    Delete,
    Select,
    SetSaveFile,
    Abort,
}

impl WindowCommand {
    pub const ALL: [Self; 6] = [
        Self::Select,
        Self::Create,
        Self::Rename,
        Self::Delete,
        Self::SetSaveFile,
        Self::Abort,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Rename => "rename",
            Self::Delete => "delete",
            Self::Select => "select",
            Self::SetSaveFile => "set_save_file",
            Self::Abort => "abort",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Create => "New",
            Self::Rename => "Rename",
            Self::Delete => "Delete",
            Self::Select => "Open",
            Self::SetSaveFile => "Change save file",
            Self::Abort => "Close",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.name() == name)
    }
}

/// Anything a key can be bound to, by the table it's in in bawa's config.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bound {
    Command(Command),
    Window(Window, WindowCommand),
    /// Answer a confirmation with yes or no.
    Answer(bool),
}

impl Bound {
    pub fn label(self) -> &'static str {
        match self {
            Self::Command(command) => command.label(),
            Self::Window(_, command) => command.label(),
            Self::Answer(true) => "Confirm",
            Self::Answer(false) => "Cancel",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Command(command) => command.name(),
            Self::Window(_, command) => command.name(),
            Self::Answer(true) => "confirm",
            Self::Answer(false) => "cancel",
        }
    }

    /// The table in `key_bindings`, if it isn't that itself.
    pub(crate) fn table(self) -> Option<&'static str> {
        match self {
            Self::Command(_) => None,
            Self::Window(Window::Games, _) => Some("game_selection"),
            Self::Window(Window::Profiles, _) => Some("profile_selection"),
            Self::Answer(_) => Some("confirmation"),
        }
    }
}

/// Where the cursor starts when an entry is renamed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenameCursor {
    #[default]
    BeforeExt,
    Start,
    End,
}

impl RenameCursor {
    pub const ALL: [Self; 3] = [Self::BeforeExt, Self::Start, Self::End];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::BeforeExt => "before_ext",
            Self::Start => "start",
            Self::End => "end",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::BeforeExt => "Before the extension",
            Self::Start => "Start",
            Self::End => "End",
        }
    }
}

/// What's left out of the old name when an entry is renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenameEmpty {
    Stem,
    Ext,
    DotExt,
    All,
}

impl RenameEmpty {
    pub const ALL: [Self; 4] = [Self::Stem, Self::Ext, Self::DotExt, Self::All];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Stem => "stem",
            Self::Ext => "ext",
            Self::DotExt => "dot_ext",
            Self::All => "all",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stem => "Only the extension",
            Self::Ext => "The name and the dot",
            Self::DotExt => "The name",
            Self::All => "Nothing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Window {
    Games,
    Profiles,
}

/// A key press. Letters are lowercase with `shift` set apart, and other
/// characters never have `shift`, since it's part of which character they are.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// A character, or a GPUI key name (`enter`, `pageup`, `f1`).
    pub key: String,
}

impl Chord {
    pub fn new(key: &str, ctrl: bool, alt: bool, shift: bool) -> Self {
        let mut chars = key.chars();
        let (key, shift) = match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_alphabetic() => {
                (c.to_lowercase().to_string(), shift || c.is_uppercase())
            }
            (Some(_), None) => (key.to_owned(), false),
            _ => (key.to_owned(), shift),
        };
        Self {
            ctrl,
            alt,
            shift,
            key,
        }
    }

    /// Parses a binding as bawa writes it, like `ctrl-f`, `G` or `shift-down`.
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let mut tokens = text.rsplit('-');
        let key = match tokens.next().unwrap_or_default() {
            "esc" => "escape",
            "del" => "delete",
            // What a terminal sends for Shift+Tab.
            "backtab" => "tab",
            key @ ("backspace" | "space" | "enter" | "left" | "right" | "up" | "down" | "home"
            | "end" | "pageup" | "pagedown" | "tab" | "delete" | "insert" | "escape") => key,
            key if key.len() == 1 => key,
            key if key
                .strip_prefix('f')
                .is_some_and(|n| n.parse::<u8>().is_ok()) =>
            {
                key
            }
            key => bail!("{key:?} is not a valid key"),
        };
        let (mut ctrl, mut alt) = (false, false);
        let mut shift = text == "backtab" || text.ends_with("-backtab");
        for token in tokens {
            match token {
                "ctrl" => ctrl = true,
                "alt" => alt = true,
                "shift" => shift = true,
                _ => bail!("{token:?} is not a valid modifier"),
            }
        }
        Ok(Self::new(key, ctrl, alt, shift))
    }
}

/// A number typed before a command, like the 5 in `5j`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count(usize);

impl Count {
    /// Take the key if it's a digit of one. A digit bawa's config binds is a
    /// key like any other.
    pub fn push(&mut self, config: &Config, chord: &Chord) -> bool {
        let digit = (chord.key.chars().next())
            .filter(|_| chord.key.len() == 1 && !chord.ctrl && !chord.alt)
            .and_then(|digit| digit.to_digit(10));
        match digit {
            Some(digit) if (digit > 0 || self.0 > 0) && config.command(chord).is_none() => {
                self.0 = (self.0 * 10 + digit as usize).min(99_999);
                true
            }
            _ => false,
        }
    }

    pub fn get(self) -> Option<usize> {
        (self.0 > 0).then_some(self.0)
    }

    pub fn take(&mut self) -> Option<usize> {
        std::mem::take(self).get()
    }
}

impl Chord {
    /// Whether bawa can have a binding for it.
    pub fn is_for_bawa(&self) -> bool {
        self.to_binding().is_ok()
    }

    /// The binding as bawa reads it, if it can be one there.
    pub(crate) fn to_binding(&self) -> Result<String> {
        let mut text = String::new();
        for (on, name) in [(self.ctrl, "ctrl-"), (self.alt, "alt-")] {
            if on {
                text += name;
            }
        }
        if self.shift && self.key.chars().count() == 1 {
            text += &self.key.to_uppercase();
        } else {
            if self.shift {
                text += "shift-";
            }
            text += match &*self.key {
                "escape" => "esc",
                "tab" if self.shift => "backtab",
                key => key,
            };
        }
        // A dash separates the keys, a space the bindings, and a character of
        // more than a byte isn't one to bawa.
        let same = Self::parse(&text).is_ok_and(|chord| chord == *self);
        if !same || !text.is_ascii() || text.contains(char::is_whitespace) {
            bail!("{self} can't be used in bawa");
        }
        Ok(text)
    }
}

/// What's wrong with a config, on one line.
fn problem(error: &anyhow::Error, text: &str) -> String {
    let Some(error) = error.downcast_ref::<toml::de::Error>() else {
        return format!("bawa's config.toml: {error:#}");
    };
    let message = error.message().replace('\n', ", ");
    match error.span().and_then(|span| text.get(..span.start)) {
        Some(before) => format!(
            "bawa's config.toml, line {}: {message}",
            before.matches('\n').count() + 1
        ),
        None => format!("bawa's config.toml: {message}"),
    }
}

/// As it's read on a keyboard: `f` is the F key, `F` is Shift+F.
impl std::fmt::Display for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        if self.key == "escape" {
            return f.write_str("Esc");
        }
        let mut chars = self.key.chars();
        if let Some(first) = chars.next() {
            write!(f, "{}{}", first.to_uppercase(), chars.as_str())?;
        }
        Ok(())
    }
}

const DEFAULTS: &[(&str, Command)] = &[
    ("j", Command::OnDown),
    ("down", Command::OnDown),
    ("k", Command::OnUp),
    ("up", Command::OnUp),
    ("h", Command::OnLeft),
    ("left", Command::OnLeft),
    ("l", Command::OnRight),
    ("right", Command::OnRight),
    ("g", Command::SelectFirst),
    ("G", Command::SelectLast),
    ("J", Command::DownDirectory),
    ("shift-down", Command::DownDirectory),
    ("K", Command::UpDirectory),
    ("shift-up", Command::UpDirectory),
    ("f", Command::LoadSaveFile),
    ("shift-alt-f", Command::LoadRandomSaveFile),
    ("ctrl-f", Command::LoadActiveSaveFile),
    ("F", Command::MarkSaveFile),
    ("i", Command::ImportSaveFile),
    ("I", Command::ImportSaveFileTopLevel),
    ("R", Command::ReplaceSaveFile),
    ("d", Command::DeleteFile),
    ("c", Command::CreateFolder),
    ("C", Command::CreateFolderTopLevel),
    ("r", Command::Rename),
    ("p", Command::MoveEntries),
    ("P", Command::MoveEntriesTopLevel),
    ("M", Command::MoveUp),
    ("m", Command::MoveDown),
    ("a", Command::OpenAllFolds),
    ("z", Command::CloseAllFolds),
    ("W", Command::OpenGameWindow),
    ("w", Command::OpenProfileWindow),
    ("ctrl-h", Command::ToggleHelp),
    ("f1", Command::ToggleHelp),
    ("/", Command::EnterSearch),
    ("n", Command::RepeatLastSearch),
    ("N", Command::RepeatLastSearchBackward),
    ("s", Command::OpenFuzzyFinder),
    ("S", Command::OpenFuzzyFinderGlobal),
    ("space", Command::MarkEntry),
    ("esc", Command::Reset),
    ("q", Command::Quit),
    ("ctrl-c", Command::Quit),
];

/// What keys do in bawa's help overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpCommand {
    ScrollUp,
    ScrollDown,
    GoToTop,
    GoToBottom,
    Abort,
}

impl HelpCommand {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "scroll_up" => Self::ScrollUp,
            "scroll_down" => Self::ScrollDown,
            "go_to_top" => Self::GoToTop,
            "go_to_bottom" => Self::GoToBottom,
            "abort" => Self::Abort,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub hide_extensions: bool,
    pub auto_mark_save_file: bool,
    /// Whether the selection follows while a search is typed.
    pub incremental_search: bool,
    pub rename_cursor: RenameCursor,
    pub rename_empty: Option<RenameEmpty>,
    bindings: Vec<(Chord, Command)>,
    /// Keys that answer a confirmation, with yes or no.
    answers: Vec<(Chord, bool)>,
    /// By [`Window`].
    windows: [Vec<(Chord, WindowCommand)>; 2],
    /// Keys in the help overlay.
    help: Vec<(Chord, HelpCommand)>,
}

fn bound<T: Copy>(keys: &[(&str, T)]) -> Vec<(Chord, T)> {
    keys.iter()
        .map(|(key, to)| (Chord::parse(key).expect("default bindings parse"), *to))
        .collect()
}

/// What else keys do in bawa's list of keys and its confirmations.
const SCROLLING: [&str; 4] = ["scroll_up", "scroll_down", "go_to_top", "go_to_bottom"];

/// Binds or, for an empty name, unbinds the keys of one of bawa's tables.
fn rebind<T>(
    bindings: &mut Vec<(Chord, T)>,
    keys: &str,
    name: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<()> {
    for key in keys.split_whitespace() {
        let chord = Chord::parse(key).with_context(|| format!("binding {key:?}"))?;
        bindings.retain(|(bound, _)| *bound != chord);
        if !name.is_empty() {
            let to = parse(name).with_context(|| format!("{name:?} is not a command"))?;
            bindings.push((chord, to));
        }
    }
    Ok(())
}

impl Default for Config {
    fn default() -> Self {
        Self {
            hide_extensions: false,
            auto_mark_save_file: false,
            incremental_search: true,
            rename_cursor: RenameCursor::default(),
            rename_empty: None,
            bindings: bound(DEFAULTS),
            answers: bound(&[("y", true), ("enter", true), ("n", false), ("esc", false)]),
            windows: {
                use WindowCommand::*;
                let shared = [
                    ("c", Create),
                    ("r", Rename),
                    ("d", Delete),
                    ("enter", Select),
                    ("escape", Abort),
                ];
                let mut games = bound(&shared);
                games.extend(bound(&[("s", SetSaveFile)]));
                [games, bound(&shared)]
            },
            help: {
                use HelpCommand::*;
                bound(&[
                    ("j", ScrollDown),
                    ("down", ScrollDown),
                    ("ctrl-e", ScrollDown),
                    ("k", ScrollUp),
                    ("up", ScrollUp),
                    ("ctrl-y", ScrollUp),
                    ("g", GoToTop),
                    ("G", GoToBottom),
                    ("esc", Abort),
                    ("q", Abort),
                ])
            },
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Rename {
    cursor: RenameCursor,
    empty: Option<RenameEmpty>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct File {
    hide_extensions: bool,
    auto_mark_save_file: bool,
    incremental_search: Option<bool>,
    rename: Rename,
    // Also holds bawa's tables per window.
    key_bindings: BTreeMap<String, toml::Value>,
}

/// What bawa does without a config.
static DEFAULT: LazyLock<Config> = LazyLock::new(Config::default);

impl Config {
    pub fn defaults() -> &'static Self {
        &DEFAULT
    }

    /// Whether `to` has the keys it has without a config.
    pub fn is_default(&self, to: Bound) -> bool {
        let (keys, default) = (self.bound(to), DEFAULT.bound(to));
        keys.len() == default.len() && keys.iter().all(|key| default.contains(key))
    }

    pub fn path() -> Option<PathBuf> {
        Some(veyveytool_folders::config_dir()?.join("bawa/config.toml"))
    }

    /// The settings in bawa's config at `path`, and what kept them from being
    /// used.
    pub fn load(path: &std::path::Path) -> (Self, Option<String>) {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (Self::default(), None);
            }
            Err(error) => {
                return (
                    Self::default(),
                    Some(format!("bawa's config.toml: {error}")),
                );
            }
        };
        match Self::parse(&text) {
            Ok(config) => (config, None),
            Err(error) => (Self::default(), Some(problem(&error, &text))),
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        let file: File = toml::from_str(text)?;
        let mut config = Self {
            hide_extensions: file.hide_extensions,
            auto_mark_save_file: file.auto_mark_save_file,
            incremental_search: file.incremental_search.unwrap_or(true),
            rename_cursor: file.rename.cursor,
            rename_empty: file.rename.empty,
            ..Self::default()
        };
        for (keys, command) in &file.key_bindings {
            if let Some(name) = command.as_str() {
                rebind(&mut config.bindings, keys, name, |name| {
                    (Command::ALL.iter().copied()).find(|command| command.name() == name)
                })?;
                continue;
            }
            let Some(table) = command.as_table() else {
                bail!("{keys:?} isn't bound to the name of a command");
            };
            for (window_keys, name) in table {
                let Some(name) = name.as_str() else {
                    bail!("{window_keys:?} in {keys} isn't bound to the name of a command");
                };
                match keys.as_str() {
                    "confirmation" => config.bind_answer(window_keys, name)?,
                    "game_selection" => rebind(
                        &mut config.windows[0],
                        window_keys,
                        name,
                        WindowCommand::parse,
                    )?,
                    "profile_selection" => {
                        rebind(&mut config.windows[1], window_keys, name, |name| {
                            WindowCommand::parse(name)
                                .filter(|command| *command != WindowCommand::SetSaveFile)
                        })?;
                    }
                    "help" => rebind(&mut config.help, window_keys, name, HelpCommand::parse)?,
                    _ => bail!("there's no window called {keys:?}"),
                }
            }
        }
        Ok(config)
    }

    fn bind_answer(&mut self, keys: &str, name: &str) -> Result<()> {
        // Keys for scrolling don't answer.
        let mut answers: Vec<_> = (self.answers.drain(..))
            .map(|(chord, yes)| (chord, Some(yes)))
            .collect();
        rebind(&mut answers, keys, name, |name| match name {
            "confirm" => Some(Some(true)),
            "cancel" => Some(Some(false)),
            _ => SCROLLING.contains(&name).then_some(None),
        })?;
        self.answers = (answers.into_iter())
            .filter_map(|(chord, answer)| Some((chord, answer?)))
            .collect();
        Ok(())
    }

    pub fn help_command(&self, chord: &Chord) -> Option<HelpCommand> {
        self.help
            .iter()
            .find(|(bound, _)| bound == chord)
            .map(|(_, command)| *command)
    }

    pub fn extra(&self, chord: &Chord) -> Option<Extra> {
        (Extra::ALL.into_iter()).find(|extra| self.extra_key(*extra).as_ref() == Some(chord))
    }

    /// The key of an [`Extra`], unless bawa's config binds it.
    pub fn extra_key(&self, extra: Extra) -> Option<Chord> {
        let chord = Chord::new(extra.key(), false, false, false);
        self.command(&chord).is_none().then_some(chord)
    }

    /// What's in the field when an entry called `name` is renamed.
    pub fn rename_start<'a>(&self, name: &'a str) -> &'a str {
        let dot = name.rfind('.');
        match (self.rename_empty, dot) {
            (Some(RenameEmpty::All), _) => "",
            (Some(RenameEmpty::Stem), Some(dot)) => &name[dot..],
            (Some(RenameEmpty::Ext), Some(dot)) => &name[..=dot],
            (Some(RenameEmpty::DotExt), Some(dot)) => &name[..dot],
            _ => name,
        }
    }

    /// The keys bound to anything.
    pub fn bound(&self, to: Bound) -> Vec<&Chord> {
        fn keys<T: PartialEq>(bindings: &[(Chord, T)], to: T) -> Vec<&Chord> {
            (bindings.iter())
                .filter_map(|(chord, bound)| (*bound == to).then_some(chord))
                .collect()
        }
        match to {
            Bound::Command(command) => keys(&self.bindings, command),
            Bound::Window(window, command) => keys(&self.windows[window as usize], command),
            Bound::Answer(yes) => keys(&self.answers, yes),
        }
    }

    /// What `chord` does where `to` is available.
    pub fn bound_to(&self, to: Bound, chord: &Chord) -> Option<Bound> {
        match to {
            Bound::Command(_) => self.command(chord).map(Bound::Command),
            Bound::Window(window, _) => self
                .window_command(window, chord)
                .map(|command| Bound::Window(window, command)),
            Bound::Answer(_) => self.answer(chord).map(Bound::Answer),
        }
    }

    /// What a key answers to a confirmation.
    pub fn answer(&self, chord: &Chord) -> Option<bool> {
        self.answers
            .iter()
            .find_map(|(bound, yes)| (bound == chord).then_some(*yes))
    }

    /// What a key does in a window, if it does anything special there.
    pub fn window_command(&self, window: Window, chord: &Chord) -> Option<WindowCommand> {
        self.windows[window as usize]
            .iter()
            .find_map(|(bound, command)| (bound == chord).then_some(*command))
    }

    /// The first key bound to `command` in a window.
    pub fn window_key(&self, window: Window, command: WindowCommand) -> Option<&Chord> {
        self.windows[window as usize]
            .iter()
            .find_map(|(chord, bound)| (*bound == command).then_some(chord))
    }

    pub fn command(&self, chord: &Chord) -> Option<Command> {
        self.bindings
            .iter()
            .find_map(|(bound, command)| (bound == chord).then_some(*command))
    }

    /// The keys bound to `command`.
    pub fn keys(&self, command: Command) -> impl Iterator<Item = &Chord> {
        self.bindings
            .iter()
            .filter_map(move |(chord, bound)| (*bound == command).then_some(chord))
    }

    /// `text`, with the first key of `command` after it.
    pub fn hint(&self, text: &str, command: Command) -> String {
        match self.keys(command).next() {
            Some(chord) => format!("{text} · {chord}"),
            None => text.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shifted_letter_is_the_same_key_however_its_written() {
        let config = Config::default();
        let find = |key, ctrl, alt, shift| config.command(&Chord::new(key, ctrl, alt, shift));
        assert_eq!(find("g", false, false, false), Some(Command::SelectFirst));
        assert_eq!(find("g", false, false, true), Some(Command::SelectLast));
        assert_eq!(find("G", false, false, true), Some(Command::SelectLast));
        assert_eq!(
            find("f", false, true, true),
            Some(Command::LoadRandomSaveFile)
        );
        assert_eq!(find("/", false, false, true), Some(Command::EnterSearch));
        assert_eq!(find("x", false, false, false), None);
    }

    #[test]
    fn a_bawa_config_changes_and_removes_bindings() {
        let config = Config::parse(
            r#"
            save_file_path = "/from/an/old/version"
            hide_extensions = true
            [theme]
            error = { fg = "Red" }
            [key_bindings]
            "x ctrl-x" = "load_save_file"
            "f" = ""
            [key_bindings.confirmation]
            "y" = ""
            "x" = "confirm"
            [key_bindings.game_selection]
            "n" = "create"
            "c" = ""
            [key_bindings.help]
            "u" = "scroll_up"
            "#,
        )
        .unwrap();
        let answer = |key| config.answer(&Chord::new(key, false, false, false));
        assert_eq!(
            [answer("y"), answer("x"), answer("enter"), answer("escape")],
            [None, Some(true), Some(true), Some(false)]
        );
        let window =
            |window, key| config.window_command(window, &Chord::new(key, false, false, false));
        assert_eq!(window(Window::Games, "n"), Some(WindowCommand::Create));
        assert_eq!(window(Window::Games, "c"), None);
        assert_eq!(window(Window::Games, "s"), Some(WindowCommand::SetSaveFile));
        assert_eq!(window(Window::Profiles, "c"), Some(WindowCommand::Create));
        assert_eq!(window(Window::Profiles, "s"), None);
        assert!(config.hide_extensions);
        let keys: Vec<_> = (config.keys(Command::LoadSaveFile))
            .map(ToString::to_string)
            .collect();
        assert_eq!(keys, ["X", "Ctrl+X"]);
        assert!(Config::parse("[key_bindings]\n\"x\" = \"nope\"").is_err());
    }
    #[test]
    fn extra_keys_leave_bawas_alone() {
        let config = Config::default();
        for extra in Extra::ALL {
            let chord = config.extra_key(extra).expect("bawa doesn't use it");
            assert_eq!(config.extra(&chord), Some(extra));
        }
        let config = Config::parse("[key_bindings]\nt = \"rename\"").unwrap();
        assert_eq!(config.extra_key(Extra::Tag), None);
        let chord = Chord::new("t", false, false, false);
        assert_eq!(config.extra(&chord), None);
        assert_eq!(config.command(&chord), Some(Command::Rename));
    }

    #[test]
    fn a_problem_says_where_it_is_on_one_line() {
        for (text, line) in [
            ("icons = true\nhide_extensions = maybe\n", 2),
            ("icons = true\n\nhide_extensions = 3\n", 3),
            ("[rename]\ncursor = \"middle\"\n", 2),
        ] {
            let error = Config::parse(text).unwrap_err();
            let problem = super::problem(&error, text);
            let start = format!("bawa's config.toml, line {line}: ");
            assert!(problem.starts_with(&start), "{problem}");
            assert!(!problem.contains('\n'), "{problem}");
        }
    }

    #[test]
    fn what_bawa_refuses_is_refused() {
        for wrong in [
            "[key_bindings.profile_selection]\nx = \"set_save_file\"\n",
            "[key_bindings.confirmation]\nx = \"maybe\"\n",
            "[key_bindings.help]\nx = \"quit\"\n",
            "[key_bindings.game]\nx = \"create\"\n",
            "[key_bindings]\nx = 3\n",
            "[key_bindings]\n\"ü\" = \"quit\"\n",
        ] {
            assert!(Config::parse(wrong).is_err(), "{wrong}");
        }
        let fine = "[key_bindings.help]\n\"q esc\" = \"abort\"\n\
                    [key_bindings.confirmation]\nn = \"go_to_top\"\n";
        let config = Config::parse(fine).unwrap();
        assert_eq!(config.answer(&Chord::parse("n").unwrap()), None);
        assert_eq!(config.answer(&Chord::parse("y").unwrap()), Some(true));
    }

    #[test]
    fn shift_tab_is_called_backtab() {
        let chord = |text| Chord::parse(text).unwrap();
        assert_eq!(chord("backtab"), chord("shift-backtab"));
        assert_ne!(chord("backtab"), chord("ctrl-backtab"));
        assert_eq!(
            chord("ctrl-backtab").to_binding().unwrap(),
            "ctrl-shift-backtab"
        );
        assert_eq!(chord("tab").to_binding().unwrap(), "tab");
    }

    #[test]
    fn digits_make_a_count_unless_theyre_bound() {
        let press = |count: &mut Count, config: &Config, key: &str| {
            count.push(config, &Chord::new(key, false, false, false))
        };
        let (mut count, config) = (Count::default(), Config::default());
        // Nothing to add a zero to.
        assert!(!press(&mut count, &config, "0"));
        assert!(press(&mut count, &config, "1") && press(&mut count, &config, "0"));
        assert!(!press(&mut count, &config, "j"));
        assert_eq!((count.take(), count.take()), (Some(10), None));
        assert!(!count.push(&config, &Chord::new("5", true, false, false)));

        let config = Config::parse("[key_bindings]\n5 = \"rename\"").unwrap();
        assert!(!press(&mut count, &config, "5") && press(&mut count, &config, "4"));
    }
}
