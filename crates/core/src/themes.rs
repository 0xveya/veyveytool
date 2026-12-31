//! The themes to choose from: the given ones, and one's own as files in the
//! `themes` folder, which can be edited by hand and passed on.
use crate::{
    appearance, config,
    settings::{Group, Part},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};
use veyveytool_theme::{Color, Role, Theme};

const FOLDER: &str = "themes";
const ENDING: &str = "toml";

/// The themes in Lua, by their names.
pub const PART: Part = Part::without_file::<BTreeMap<String, Written>>("themes", Group::Look)
    .checked(check)
    .exported(to_export);

/// A theme as it's in Lua, where the name is before it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Written {
    /// The given theme it's made from.
    #[serde(skip_serializing_if = "Option::is_none")]
    base: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(schema_with = "veyveytool_theme::colors_by::<Role>")]
    colors: BTreeMap<Role, Color>,
}

/// What's wrong with themes in Lua, if anything.
fn check(themes: toml::Table) -> Result<(), String> {
    let themes: BTreeMap<String, Written> =
        (themes.try_into()).map_err(|error: toml::de::Error| error.message().to_owned())?;
    let given = veyveytool_theme::given();
    for base in themes.values().filter_map(|theme| theme.base.as_ref()) {
        if !given.iter().any(|theme| theme.name == *base) {
            let names: Vec<_> = given.iter().map(|theme| theme.name.as_str()).collect();
            return Err(format!(
                "base takes one of {}, not {base:?}",
                names.join(", ")
            ));
        }
    }
    Ok(())
}

/// The themes in Lua.
fn written() -> Vec<Theme> {
    let layer = config::layer();
    let themes = layer.part(PART.name()).cloned().unwrap_or_default();
    let themes: BTreeMap<String, Written> = themes.try_into().unwrap_or_default();
    let themes = themes.into_iter().map(|(name, theme)| Theme {
        name,
        base: theme.base,
        colors: theme.colors,
    });
    themes.collect()
}

/// One's own themes and those in Lua, as they are there.
fn to_export() -> Result<toml::Table> {
    let (themes, _) = Themes::load("");
    let given = &themes.given;
    let own = themes.own.iter().map(|own| &own.theme);
    let all: BTreeMap<_, _> = (own.chain(&themes.written))
        .map(|theme| {
            let base = (theme.base.clone()).filter(|base| given.iter().any(|it| it.name == *base));
            let colors = theme.colors.clone();
            (theme.name.clone(), Written { base, colors })
        })
        .collect();
    Ok(toml::Table::try_from(all)?)
}

/// A theme of one's own.
#[derive(Clone, Debug, PartialEq)]
struct Own {
    theme: Theme,
    file: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Themes {
    given: Vec<Theme>,
    /// Those in Lua, which can't be changed here either.
    written: Vec<Theme>,
    own: Vec<Own>,
    /// The name of the one in use.
    chosen: String,
    /// What was in the folder when it was read.
    read: Vec<(PathBuf, Option<SystemTime>)>,
}

impl Default for Themes {
    fn default() -> Self {
        let given = veyveytool_theme::given();
        Self {
            chosen: given[0].name.clone(),
            given,
            written: Vec::new(),
            own: Vec::new(),
            read: Vec::new(),
        }
    }
}

/// The folder with one's own themes.
pub fn folder() -> Result<PathBuf> {
    Ok(config::dir()?.join(FOLDER))
}

fn files(folder: &Path) -> Vec<(PathBuf, Option<SystemTime>)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.filter_map(|entry| {
        let path = entry.path();
        let is_theme = path.extension().is_some_and(|ending| ending == ENDING);
        is_theme.then(|| (path, entry.metadata().and_then(|data| data.modified()).ok()))
    });
    let mut files: Vec<_> = files.collect();
    files.sort();
    files
}

fn is_name(name: &str, other: &str) -> bool {
    name.trim().to_lowercase() == other.trim().to_lowercase()
}

impl Themes {
    /// The themes with the one named `chosen` in use, and what's wrong with
    /// files that can't be read.
    pub fn load(chosen: &str) -> (Self, Vec<String>) {
        match folder() {
            Ok(folder) => Self::load_from(&folder, chosen),
            Err(error) => (Self::default(), vec![format!("Themes: {error:#}")]),
        }
    }

    fn load_from(folder: &Path, chosen: &str) -> (Self, Vec<String>) {
        let mut themes = Self {
            read: files(folder),
            ..Self::default()
        };
        let mut problems = Vec::new();
        for (file, _) in themes.read.clone() {
            let text = fs::read_to_string(&file).map_err(|error| error.to_string());
            match text.and_then(|text| Theme::parse(&text)) {
                Ok(mut theme) => {
                    theme.name = themes.free_name(&theme.name);
                    themes.own.push(Own { theme, file });
                }
                Err(error) => {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    let error = error.lines().next().unwrap_or_default();
                    problems.push(format!("Theme {name}: {error}"));
                }
            }
        }
        // One with the name of an own one stands in for it.
        themes.written = written();
        if let Some(theme) = themes.get(chosen) {
            themes.chosen = theme.name.clone();
        }
        (themes, problems)
    }

    /// Reads the folder again if something in it changed.
    pub fn read_changes(&mut self) -> Option<Vec<String>> {
        let folder = folder().ok()?;
        self.read_changes_in(&folder)
    }

    /// Takes over the themes that are in Lua now.
    pub fn read_written(&mut self) {
        self.written = written();
    }

    fn read_changes_in(&mut self, folder: &Path) -> Option<Vec<String>> {
        if files(folder) == self.read {
            return None;
        }
        let (themes, problems) = Self::load_from(folder, &self.chosen);
        *self = themes;
        Some(problems)
    }

    pub fn all(&self) -> impl Iterator<Item = &Theme> {
        let is_written = |theme: &&Theme| {
            let mut written = self.written.iter();
            written.any(|other| is_name(&other.name, &theme.name))
        };
        let own = self.own.iter().map(|own| &own.theme);
        (self.given.iter().filter(move |theme| !is_written(theme)))
            .chain(&self.written)
            .chain(own.filter(move |theme| !is_written(theme)))
    }

    pub fn get(&self, name: &str) -> Option<&Theme> {
        self.all().find(|theme| is_name(&theme.name, name))
    }

    /// The one in use.
    pub fn current(&self) -> &Theme {
        self.get(&self.chosen).unwrap_or(&self.given[0])
    }

    /// Whether the one in use can be changed.
    pub fn is_own(&self) -> bool {
        self.own().is_some()
    }

    fn own(&self) -> Option<usize> {
        let mut written = self.written.iter();
        if written.any(|theme| is_name(&theme.name, &self.chosen)) {
            return None;
        }
        (self.own.iter()).position(|own| own.theme.name == self.chosen)
    }

    pub fn choose(&mut self, name: &str) -> bool {
        let Some(theme) = self.get(name) else {
            return false;
        };
        self.chosen = theme.name.clone();
        true
    }

    /// Gives the theme in use a color, or takes it away again so that it comes
    /// from the others. A given theme stays, and a copy of it is changed.
    pub fn set(&mut self, role: Role, color: Option<Color>) {
        let index = self.own().unwrap_or_else(|| {
            self.copy();
            self.own.len() - 1
        });
        let colors = &mut self.own[index].theme.colors;
        match color {
            Some(color) => colors.insert(role, color),
            None => colors.remove(&role),
        };
    }

    /// Makes a theme from the one in use, and uses it.
    pub fn copy(&mut self) {
        let theme = self.current();
        let is_written = self.written.contains(theme);
        let theme = if self.is_own() {
            theme.clone()
        } else if is_written {
            Theme {
                name: format!("My {}", theme.name),
                ..theme.clone()
            }
        } else {
            Theme {
                name: format!("My {}", theme.name),
                base: Some(theme.name.clone()),
                ..Theme::default()
            }
        };
        self.add(theme);
    }

    /// Adds a theme and uses it.
    pub fn add(&mut self, mut theme: Theme) {
        theme.name = self.free_name(&theme.name);
        self.chosen = theme.name.clone();
        let file = self.free_file(&theme.name);
        self.own.push(Own { theme, file });
    }

    /// Renames the one in use. Nothing happens to a given one, or with a name
    /// another one has.
    pub fn rename(&mut self, name: &str) -> bool {
        let name = name.trim();
        let Some(index) = self.own() else {
            return false;
        };
        let is_taken =
            (self.all()).any(|theme| theme.name != self.chosen && is_name(&theme.name, name));
        if name.is_empty() || is_taken {
            return false;
        }
        self.own[index].theme.name = name.to_owned();
        self.chosen = name.to_owned();
        true
    }

    fn free_name(&self, name: &str) -> String {
        let name = name.trim();
        let mut names =
            std::iter::once(name.to_owned()).chain((2..).map(|count| format!("{name} {count}")));
        let free = names.find(|name| self.get(name).is_none());
        free.unwrap_or_default()
    }

    /// A file name for a theme, relative to the folder.
    fn free_file(&self, name: &str) -> PathBuf {
        let letters = name
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '-' });
        let name: String = letters.collect::<String>().to_lowercase();
        let name = match name.trim_matches('-') {
            "" => "theme",
            name => name,
        };
        let is_taken = |file: &Path| {
            let mut own = self.own.iter();
            own.any(|own| own.file.file_name() == file.file_name())
                || self
                    .read
                    .iter()
                    .any(|(read, _)| read.file_name() == file.file_name())
        };
        let mut files = std::iter::once(PathBuf::from(format!("{name}.{ENDING}")))
            .chain((2..).map(|count| PathBuf::from(format!("{name}-{count}.{ENDING}"))));
        files.find(|file| !is_taken(file)).unwrap_or_default()
    }

    /// Deletes the file of the one in use, which goes back to a given one.
    pub fn remove(&mut self) -> Result<Option<Theme>> {
        self.remove_in(&folder()?)
    }

    fn remove_in(&mut self, folder: &Path) -> Result<Option<Theme>> {
        let Some(index) = self.own() else {
            return Ok(None);
        };
        let file = folder.join(&self.own[index].file);
        match fs::remove_file(&file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(error).with_context(|| format!("Delete {}", file.display()));
            }
            _ => {}
        }
        let own = self.own.remove(index);
        self.chosen = self.given[0].name.clone();
        self.read = files(folder);
        Ok(Some(own.theme))
    }

    /// Writes which one is in use, and its file if it's one's own.
    pub fn save(&self) -> Result<()> {
        appearance::save_theme(&self.chosen)?;
        self.save_in(&folder()?)
    }

    fn save_in(&self, folder: &Path) -> Result<()> {
        let Some(index) = self.own() else {
            return Ok(());
        };
        let own = &self.own[index];
        let text = own.theme.text().map_err(anyhow::Error::msg)?;
        let file = folder.join(&own.file);
        if fs::read_to_string(&file).is_ok_and(|old| old == text) {
            return Ok(());
        }
        fs::create_dir_all(folder)?;
        veyveytool_hotkeys::atomic_write(&file, &text)
            .with_context(|| format!("Save {}", file.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PINK: Color = Color(0xff_00ff);

    #[test]
    fn a_written_theme_is_there_and_stays_as_it_is() {
        let folder = tempfile::tempdir().unwrap();
        let (mut themes, _) = Themes::load_from(folder.path(), "ice");
        themes.written = vec![Theme {
            name: "Ice".into(),
            base: Some("Rose".into()),
            colors: BTreeMap::from([(Role::Accent, PINK)]),
        }];
        assert_eq!(themes.all().filter(|theme| theme.name == "Ice").count(), 1);
        assert_eq!(themes.current().colors[&Role::Accent], PINK);
        assert!(!themes.is_own());
        themes.set(Role::Text, Some(PINK));
        assert_eq!(themes.current().name, "My Ice");
        assert_eq!(themes.current().base.as_deref(), Some("Rose"));
        assert_eq!(themes.current().colors.len(), 2);
    }

    #[test]
    fn a_written_theme_stands_in_for_an_own_one() {
        let folder = tempfile::tempdir().unwrap();
        let (mut themes, _) = Themes::load_from(folder.path(), "ice");
        themes.copy();
        assert!(themes.is_own());
        let (name, count) = (themes.current().name.clone(), themes.all().count());
        themes.written = vec![Theme {
            name,
            colors: BTreeMap::from([(Role::Accent, PINK)]),
            ..Theme::default()
        }];
        assert!(!themes.is_own());
        assert_eq!(themes.all().count(), count);
        assert_eq!(themes.current().colors[&Role::Accent], PINK);
    }

    #[test]
    fn a_written_theme_needs_a_base_that_exists() {
        let read = |text: &str| check(toml::from_str(text).unwrap());
        assert_eq!(
            read("[Mine]\nbase = 'Rose'\n[Mine.colors]\ntext = '#ffffff'"),
            Ok(())
        );
        assert!(
            read("[Mine]\nbase = 'Rosy'")
                .unwrap_err()
                .contains("\"Rosy\"")
        );
        assert!(read("[Mine]\nname = 'x'").is_err());
    }

    #[test]
    fn changing_a_given_theme_makes_a_copy() {
        let folder = tempfile::tempdir().unwrap();
        let (mut themes, problems) = Themes::load_from(folder.path(), "ice");
        assert_eq!((themes.current().name.as_str(), problems.len()), ("Ice", 0));
        themes.set(Role::Accent, Some(PINK));
        assert_eq!(themes.current().name, "My Ice");
        assert_ne!(themes.get("Ice").unwrap().palette().accent, PINK);
        assert_eq!(themes.current().colors.len(), 1);
        themes.set(Role::Text, Some(PINK));
        themes.set(Role::Text, None);
        assert_eq!(
            themes.current().palette().text,
            themes.get("Ice").unwrap().palette().text
        );
        themes.save_in(folder.path()).unwrap();
        assert!(folder.path().join("my-ice.toml").exists());

        let (again, _) = Themes::load_from(folder.path(), "my ice");
        assert_eq!(again.current(), themes.current());
        assert!(again.is_own());
        // Without its file it's back to the first one.
        themes.remove_in(folder.path()).unwrap().unwrap();
        assert_eq!(themes.current().name, "Rose");
        assert_eq!(files(folder.path()), []);
    }

    #[test]
    fn names_stay_apart() {
        let folder = tempfile::tempdir().unwrap();
        let (mut themes, _) = Themes::load_from(folder.path(), "");
        for expected in ["Nord 2", "Nord 3"] {
            themes.add(themes.get("Nord").unwrap().clone());
            assert_eq!(themes.current().name, expected);
            themes.save_in(folder.path()).unwrap();
        }
        assert_eq!(files(folder.path()).len(), 2);
        assert!(!themes.rename("nord"));
        assert!(!themes.rename(" "));
        assert!(themes.rename(" NORD 3 "));
        assert_eq!(themes.current().name, "NORD 3");
        // Names no file can have.
        themes.add(Theme {
            name: "../\u{1f339}".into(),
            ..Theme::default()
        });
        assert_eq!(themes.own.last().unwrap().file, Path::new("theme.toml"));
    }

    #[test]
    fn files_from_others_are_read_when_they_come() {
        let folder = tempfile::tempdir().unwrap();
        let (mut themes, _) = Themes::load_from(folder.path(), "");
        assert_eq!(themes.read_changes_in(folder.path()), None);
        fs::write(folder.path().join("a.toml"), "name = 'Rose'").unwrap();
        fs::write(
            folder.path().join("b.toml"),
            "name = 'B'\n[colors]\ntext = 'red'",
        )
        .unwrap();
        fs::write(folder.path().join("notes.txt"), "").unwrap();
        let problems = themes.read_changes_in(folder.path()).unwrap();
        assert_eq!(problems.len(), 1);
        assert!(problems[0].starts_with("Theme b.toml: "), "{problems:?}");
        assert!(themes.get("Rose 2").is_some());
        assert_eq!(themes.read_changes_in(folder.path()), None);
    }
}
