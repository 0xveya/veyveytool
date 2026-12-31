//! What veyveytool stores with a save or folder in bawa's entry metadata.
//!
//! Keys start with `veyveytool.`, as bawa asks of apps; keys of other apps
//! are shown but never changed. A value that doesn't parse (written by a newer
//! version, say) is treated as missing for display and left alone on disk
//! until the user edits it.
use crate::characters::Character;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
pub use veyveytool_links::Link;

pub const NOTE: &str = "veyveytool.note";
pub const LINKS: &str = "veyveytool.links";
pub const SNAPSHOT: &str = "veyveytool.snapshot";
pub const FIELDS: &str = "veyveytool.fields";
pub const TAGS: &str = "veyveytool.tags";
pub const RUNS: &str = "veyveytool.runs";
pub const READ_ONLY: &str = "veyveytool.read_only";
pub const FOUGHT: &str = "veyveytool.fought";
pub const SETTINGS: &str = "veyveytool.settings";

/// Fields every save can have, in the order they're shown. Others are the
/// user's own.
pub const KNOWN_FIELDS: [&str; 5] = ["boss", "weapon", "area", "ng", "level"];
/// What tags are called where fields are named.
pub const TAG_KEY: &str = "tag";
/// What the character's name is called there. It isn't shown as a field.
pub const CHARACTER: &str = "character";

/// What the attached game said when the save was imported.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Unix time in milliseconds.
    pub at_ms: u64,
    pub game: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<[u8; 4]>,
    /// Player values as shown in Practice, in order: level, souls, stats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stats: Vec<(String, String)>,
    /// Fields it could tell, like `boss` and `weapon`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, String>,
    /// The bosses that were dead, if that was known; the others were alive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub killed: Option<Vec<String>>,
}

/// A split of a run the save is for, or only the run. The names are what to
/// show when the run is gone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    pub run: String,
    pub run_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub split: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub split_name: String,
}

impl Pair {
    fn same_target(&self, other: &Self) -> bool {
        (&self.run, &self.split) == (&other.run, &other.split)
    }

    pub fn label(&self) -> String {
        if self.split_name.is_empty() {
            self.run_name.clone()
        } else {
            format!("{} · {}", self.run_name, self.split_name)
        }
    }
}

/// A setting of the game that's changed when the save is loaded, by the name
/// of its command, like `no-death`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    pub command: String,
    /// What the command takes: `on` or `off`.
    pub value: String,
}

impl Setting {
    pub fn new(command: &str, on: bool) -> Self {
        Self {
            command: command.into(),
            value: if on { "on" } else { "off" }.into(),
        }
    }

    /// `None` if it takes something else, which a newer version stored.
    pub fn on(&self) -> Option<bool> {
        match &*self.value {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        }
    }
}

/// What applies to an entry, given its own settings and then those of the
/// folders around it, from the inside out: the nearest wins. Each comes with
/// how far out it was found.
pub fn effective<'a>(around: impl Iterator<Item = &'a [Setting]>) -> Vec<(usize, &'a Setting)> {
    let mut found: Vec<(usize, &Setting)> = Vec::new();
    for (far, settings) in around.enumerate() {
        for setting in settings {
            if !found
                .iter()
                .any(|(_, near)| near.command == setting.command)
            {
                found.push((far, setting));
            }
        }
    }
    found
}

/// A field to show, with the user's value or else the detected one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field<'a> {
    pub key: &'a str,
    pub value: &'a str,
    pub detected: Option<&'a str>,
    /// Set by the user.
    pub is_set: bool,
}

/// An entry's metadata, parsed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub note: String,
    pub links: Vec<Link>,
    pub snapshot: Option<Snapshot>,
    /// Fields the user set, or hid if they're `None`.
    pub fields: BTreeMap<String, Option<String>>,
    pub tags: Vec<String>,
    pub runs: Vec<Pair>,
    /// The game can't save over it once it's loaded.
    pub read_only: bool,
    /// What it changes in the game when it's loaded.
    pub settings: Vec<Setting>,
    /// Bosses that were fought right after it was loaded, in order.
    pub fought: Vec<String>,
    /// Who was played last in it, if its file says that.
    pub character: Option<Character>,
    /// The character's level as a field.
    level: Option<String>,
    /// Keys other apps stored, with their values as text.
    pub other: Vec<(String, String)>,
}

impl Meta {
    pub fn parse(map: &Map<String, Value>) -> Self {
        let mut meta = Self::default();
        for (key, value) in map {
            match key.as_str() {
                NOTE => meta.note = value.as_str().unwrap_or_default().to_owned(),
                LINKS => {
                    meta.links = (value.as_array().into_iter().flatten())
                        .filter_map(|link| Link::deserialize(link).ok())
                        .collect();
                }
                SNAPSHOT => meta.snapshot = Snapshot::deserialize(value).ok(),
                FIELDS => {
                    meta.fields = (value.as_object().into_iter().flatten())
                        .filter_map(|(key, value)| {
                            let value = match value {
                                Value::Null => None,
                                Value::String(text) => Some(text.clone()),
                                Value::Number(number) => Some(number.to_string()),
                                Value::Bool(on) => Some(on.to_string()),
                                _ => return None,
                            };
                            Some((key.clone(), value))
                        })
                        .collect();
                }
                TAGS => meta.tags = texts(value),
                FOUGHT => meta.fought = texts(value),
                RUNS => {
                    meta.runs = (value.as_array().into_iter().flatten())
                        .filter_map(|pair| Pair::deserialize(pair).ok())
                        .collect();
                }
                READ_ONLY => meta.read_only = value.as_bool() == Some(true),
                SETTINGS => {
                    meta.settings = (value.as_array().into_iter().flatten())
                        .filter_map(|setting| Setting::deserialize(setting).ok())
                        .collect();
                }
                key if key.starts_with("veyveytool.") => {}
                _ => meta.other.push((
                    key.clone(),
                    match value {
                        Value::String(text) => text.clone(),
                        value => value.to_string(),
                    },
                )),
            }
        }
        meta.other.sort();
        meta
    }

    /// With what its file says.
    pub(crate) fn of_character(self, character: Option<&Character>) -> Self {
        Self {
            level: character.map(|one| one.level.to_string()),
            character: character.cloned(),
            ..self
        }
    }

    /// The value of a field: the user's, or else the detected one.
    pub fn field(&self, key: &str) -> Option<&str> {
        match self.fields.get(key) {
            Some(value) => value.as_deref(),
            None => self.detected(key),
        }
    }

    fn detected(&self, key: &str) -> Option<&str> {
        let told = (self.snapshot.as_ref()).and_then(|taken| taken.facts.get(key));
        (told.or_else(|| match key {
            "boss" => self.fought.first(),
            "level" => self.level.as_ref(),
            CHARACTER => Some(&self.character.as_ref()?.name),
            _ => None,
        }))
        .map(String::as_str)
    }

    /// Every field with a value: known ones first, then the user's own.
    pub fn fields(&self) -> Vec<Field<'_>> {
        let facts = self.snapshot.iter().flat_map(|taken| taken.facts.keys());
        let mut own: Vec<&str> = (self.fields.keys().chain(facts))
            .map(String::as_str)
            .filter(|key| !KNOWN_FIELDS.contains(key))
            .collect();
        own.sort_unstable();
        own.dedup();
        (KNOWN_FIELDS.into_iter().chain(own))
            .filter_map(|key| {
                Some(Field {
                    key,
                    value: self.field(key)?,
                    detected: self.detected(key),
                    is_set: self.fields.contains_key(key),
                })
            })
            .collect()
    }

    /// Whether one of these bosses was dead, if that's known.
    pub(crate) fn is_killed(&self, names: &[String]) -> Option<bool> {
        let killed = self.snapshot.as_ref()?.killed.as_ref()?;
        Some((killed.iter()).any(|boss| {
            let boss = boss.to_lowercase();
            names.iter().any(|name| boss.contains(name.as_str()))
        }))
    }

    /// Everything the user might look for, in one line.
    pub fn text(&self) -> String {
        let mut parts: Vec<String> = self.runs.iter().map(Pair::label).collect();
        parts.extend(self.fields().iter().map(|field| field.value.to_owned()));
        parts.extend(self.field(CHARACTER).map(ToOwned::to_owned));
        parts.extend(self.tags.iter().map(|tag| format!("#{tag}")));
        for name in (self.links.iter().map(|link| &link.name)).chain(
            self.snapshot
                .iter()
                .filter_map(|taken| taken.place.as_ref()),
        ) {
            if !parts.contains(name) {
                parts.push(name.clone());
            }
        }
        if !self.note.is_empty() {
            parts.push(self.note.replace('\n', " "));
        }
        parts.join(" · ")
    }
}

fn texts(value: &Value) -> Vec<String> {
    (value.as_array().into_iter().flatten())
        .filter_map(|text| Some(text.as_str()?.to_owned()))
        .collect()
}

/// Tags from text, lowercase and without `#`, split at spaces and commas.
pub fn parse_tags(text: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for tag in text.split(|c: char| c == ',' || c.is_whitespace()) {
        let tag: String = tag.trim_start_matches('#').to_lowercase();
        let tag: String = tag.chars().filter(|c| *c != '"').take(32).collect();
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

/// How a field is stored: in lowercase and without what filters are made of.
pub fn field_key(name: &str) -> String {
    let key: String = (name.trim().to_lowercase().chars())
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .filter(|c| !matches!(c, ':' | '"' | ',' | '#'))
        .collect();
    key.trim_start_matches('-').to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldEdit {
    Set(String),
    /// Show no value, even if one is detected.
    Hide,
    /// Go back to the detected value, or to none.
    Reset,
}

/// A change to what an entry is about.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Field(String, FieldEdit),
    /// Add or remove these.
    Tag(String, bool),
    Pair(Pair, bool),
    Link(Link, bool),
    ReadOnly(bool),
    /// Change this when it's loaded, or no longer.
    Setting(Setting, bool),
}

impl Edit {
    pub fn apply(&self, map: &mut Map<String, Value>) {
        match self {
            Self::Field(key, edit) => set_field(map, key, edit),
            Self::Tag(tag, on) => set_tag(map, tag, *on),
            Self::Pair(pair, on) => set_pair(map, pair, *on),
            Self::Link(link, on) => set_link(map, link, *on),
            Self::Setting(setting, on) => set_setting(map, setting, *on),
            Self::ReadOnly(true) => {
                map.insert(READ_ONLY.into(), true.into());
            }
            Self::ReadOnly(false) => {
                map.remove(READ_ONLY);
            }
        }
    }
}

pub fn set_field(map: &mut Map<String, Value>, key: &str, edit: &FieldEdit) {
    let mut fields = match map.remove(FIELDS) {
        Some(Value::Object(fields)) => fields,
        _ => Map::new(),
    };
    match edit {
        FieldEdit::Set(value) if !value.trim().is_empty() => {
            fields.insert(key.into(), value.trim().into());
        }
        FieldEdit::Hide => {
            fields.insert(key.into(), Value::Null);
        }
        _ => {
            fields.remove(key);
        }
    }
    if !fields.is_empty() {
        map.insert(FIELDS.into(), fields.into());
    }
}

/// Add or remove a value of a list, leaving those that can't be read.
fn set_listed(
    map: &mut Map<String, Value>,
    list: &str,
    value: Value,
    is_it: impl Fn(&Value) -> bool,
    listed: bool,
) {
    let mut values = match map.remove(list) {
        Some(Value::Array(values)) => values,
        _ => Vec::new(),
    };
    let at = values.iter().position(&is_it);
    values.retain(|value| !is_it(value));
    if listed {
        values.insert(at.unwrap_or(values.len()), value);
    }
    if !values.is_empty() {
        map.insert(list.into(), values.into());
    }
}

pub fn set_tag(map: &mut Map<String, Value>, tag: &str, tagged: bool) {
    let is_it = |value: &Value| value.as_str() == Some(tag);
    set_listed(map, TAGS, tag.into(), is_it, tagged);
}

pub fn set_pair(map: &mut Map<String, Value>, pair: &Pair, paired: bool) {
    let is_it = |value: &Value| Pair::deserialize(value).is_ok_and(|other| other.same_target(pair));
    let value = serde_json::to_value(pair).expect("pairs are plain data");
    set_listed(map, RUNS, value, is_it, paired);
}

/// Add a setting, in place of what its command was set to, or remove it.
pub fn set_setting(map: &mut Map<String, Value>, setting: &Setting, kept: bool) {
    let is_it = |value: &Value| {
        Setting::deserialize(value).is_ok_and(|other| other.command == setting.command)
    };
    let value = serde_json::to_value(setting).expect("settings are plain data");
    set_listed(map, SETTINGS, value, is_it, kept);
}

pub fn set_note(map: &mut Map<String, Value>, note: &str) {
    if note.trim().is_empty() {
        map.remove(NOTE);
    } else {
        map.insert(NOTE.into(), note.into());
    }
}

/// Add or remove one link, leaving links this version can't read in place.
pub fn set_link(map: &mut Map<String, Value>, link: &Link, linked: bool) {
    let is_it = |value: &Value| Link::deserialize(value).is_ok_and(|other| other.same_target(link));
    let value = serde_json::to_value(link).expect("links are plain data");
    set_listed(map, LINKS, value, is_it, linked);
}

/// Keep that this boss was fought right after the save was loaded.
pub fn add_fought(map: &mut Map<String, Value>, boss: &str) {
    let mut fought = map.remove(FOUGHT).as_ref().map(texts).unwrap_or_default();
    if !fought.iter().any(|other| other == boss) {
        fought.push(boss.to_owned());
    }
    map.insert(FOUGHT.into(), fought.into());
}

pub fn set_snapshot(map: &mut Map<String, Value>, snapshot: &Snapshot) {
    map.insert(
        SNAPSHOT.into(),
        serde_json::to_value(snapshot).expect("snapshots are plain data"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn link(id: &str) -> Link {
        Link {
            kind: "place".into(),
            game: "dark-souls-1".into(),
            id: id.into(),
            name: id.to_uppercase(),
        }
    }

    #[test]
    fn edits_keep_what_other_apps_and_versions_stored() {
        let mut map = Map::new();
        map.insert("other.app".into(), json!({ "a": 1 }));
        map.insert(LINKS.into(), json!([{ "shape": "newer" }]));
        set_link(&mut map, &link("a"), true);
        set_link(&mut map, &link("a"), true);
        set_link(&mut map, &link("b"), true);
        set_note(&mut map, "roll left");
        let meta = Meta::parse(&map);
        // One link this version can't read hides none of the readable ones.
        assert_eq!(map[LINKS].as_array().unwrap().len(), 3);
        assert_eq!(meta.links, [link("a"), link("b")]);
        assert_eq!(meta.note, "roll left");
        assert_eq!(meta.other, [("other.app".into(), r#"{"a":1}"#.into())]);

        set_link(&mut map, &link("a"), false);
        set_link(&mut map, &link("b"), false);
        set_note(&mut map, "  ");
        assert_eq!(map[LINKS], json!([{ "shape": "newer" }]));
        assert!(!map.contains_key(NOTE));
        assert_eq!(map["other.app"], json!({ "a": 1 }));
    }
    #[test]
    fn the_users_value_wins_and_can_be_taken_back() {
        let mut map = Map::new();
        let mut taken = Snapshot::default();
        for (key, value) in [("boss", "Sif"), ("ng", "0")] {
            taken.facts.insert(key.into(), value.into());
        }
        set_snapshot(&mut map, &taken);
        let set = |value: &str| FieldEdit::Set(value.into());
        set_field(&mut map, "boss", &set(" Artorias "));
        set_field(&mut map, "strat", &set("parry"));
        set_field(&mut map, "ng", &FieldEdit::Hide);
        let meta = Meta::parse(&map);
        let shown: Vec<_> = (meta.fields().iter())
            .map(|field| (field.key.to_owned(), field.value.to_owned(), field.is_set))
            .collect();
        assert_eq!(
            shown,
            [
                ("boss".to_owned(), "Artorias".to_owned(), true),
                ("strat".to_owned(), "parry".to_owned(), true),
            ]
        );
        assert_eq!(meta.fields()[0].detected, Some("Sif"));

        // Importing again changes what's detected, not what the user set.
        taken.facts.insert("boss".into(), "Quelaag".into());
        set_snapshot(&mut map, &taken);
        assert_eq!(Meta::parse(&map).field("boss"), Some("Artorias"));
        for key in ["boss", "strat", "ng"] {
            set_field(&mut map, key, &FieldEdit::Reset);
        }
        assert!(!map.contains_key(FIELDS));
        assert_eq!(Meta::parse(&map).field("boss"), Some("Quelaag"));
        assert_eq!(Meta::parse(&map).field("ng"), Some("0"));
    }

    #[test]
    fn settings_are_replaced_by_command_and_the_nearest_wins() {
        let mut map = Map::new();
        map.insert(SETTINGS.into(), json!([{ "shape": "newer" }]));
        for (command, on) in [("no-death", true), ("one-shot", true), ("no-death", false)] {
            set_setting(&mut map, &Setting::new(command, on), true);
        }
        let own = Meta::parse(&map).settings;
        assert_eq!(
            own,
            [
                Setting::new("no-death", false),
                Setting::new("one-shot", true)
            ]
        );
        let folder = [Setting::new("no-death", true), Setting::new("silent", true)];
        assert_eq!(
            effective([&own[..], &[], &folder].into_iter()),
            [(0, &own[0]), (0, &own[1]), (2, &folder[1])]
        );
        for setting in &own {
            set_setting(&mut map, setting, false);
        }
        assert_eq!(map[SETTINGS], json!([{ "shape": "newer" }]));
    }

    #[test]
    fn tags_and_pairs_are_added_once() {
        assert_eq!(
            parse_tags("#Hitless, rtsr  hitless #"),
            ["hitless".to_owned(), "rtsr".to_owned()]
        );
        assert_eq!(field_key(" My Field: #1 "), "my-field-1");
        let mut map = Map::new();
        let pair = |run_name: &str, split: &str| Pair {
            run: "r1".into(),
            run_name: run_name.into(),
            split: split.into(),
            split_name: split.to_uppercase(),
        };
        for tag in ["a", "b", "a"] {
            set_tag(&mut map, tag, true);
        }
        set_pair(&mut map, &pair("Old name", "s1"), true);
        set_pair(&mut map, &pair("Any%", "s2"), true);
        set_pair(&mut map, &pair("Any%", "s1"), true);
        let meta = Meta::parse(&map);
        assert_eq!(meta.tags, ["a", "b"]);
        assert_eq!(meta.runs, [pair("Any%", "s1"), pair("Any%", "s2")]);
        assert_eq!(meta.runs[0].label(), "Any% · S1");
        set_tag(&mut map, "a", false);
        set_tag(&mut map, "b", false);
        set_pair(&mut map, &pair("", "s1"), false);
        set_pair(&mut map, &pair("", "s2"), false);
        assert!(map.is_empty());
    }
}
