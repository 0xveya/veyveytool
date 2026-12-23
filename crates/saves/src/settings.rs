//! Changing bawa's `config.toml`, which bawa and veyveytool both follow.
//! Comments and whatever isn't changed stay as they are.
use crate::keys::{Bound, Chord, Config, RenameCursor, RenameEmpty};
use anyhow::{Context, Result, anyhow, bail};
use std::{fs, path::Path};
use toml_edit::{Decor, DocumentMut, InlineTable, Item, RawString, Table, TableLike, Value, value};

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    HideExtensions(bool),
    /// Make each save active as soon as it's selected.
    AutoMark(bool),
    IncrementalSearch(bool),
    RenameCursor(RenameCursor),
    RenameEmpty(Option<RenameEmpty>),
    /// Take a key from what it did and let it do this.
    Bind(Bound, Chord),
    Unbind(Bound, Chord),
    /// Back to the keys something has without a config.
    Reset(Bound),
}

impl Change {
    /// Write the change to the config at `path`, and read what's in it then.
    pub fn save_to(&self, path: &Path) -> Result<Config> {
        for _ in 0..3 {
            let text = read(path)?;
            let changed = self.apply(&text)?;
            let config = Config::parse(&changed)?;
            // Someone else may have saved it since.
            if changed == text || write(path, &text, &changed)? {
                return Ok(config);
            }
        }
        bail!("{} keeps changing", path.display())
    }

    fn apply(&self, text: &str) -> Result<String> {
        // A file with a mistake in it is left alone until that's fixed.
        let config = Config::parse(text).context("fix bawa's config.toml first")?;
        let mut file: DocumentMut = text.parse()?;
        match self {
            Self::HideExtensions(on) => set(&mut file, "hide_extensions", (*on).into()),
            Self::AutoMark(on) => set(&mut file, "auto_mark_save_file", (*on).into()),
            Self::IncrementalSearch(on) => set(&mut file, "incremental_search", (*on).into()),
            Self::RenameCursor(cursor) => {
                rename(&mut file)?.insert("cursor", value(cursor.name()));
            }
            Self::RenameEmpty(Some(empty)) => {
                rename(&mut file)?.insert("empty", value(empty.name()));
            }
            Self::RenameEmpty(None) => {
                rename(&mut file)?.remove("empty");
            }
            Self::Bind(to, chord) => bind(&mut file, *to, chord, true)?,
            Self::Unbind(from, chord) => bind(&mut file, *from, chord, false)?,
            Self::Reset(of) => {
                let default = Config::default();
                for chord in config.bound(*of) {
                    if default.bound_to(*of, chord) != Some(*of) {
                        let before = default.bound_to(*of, chord).unwrap_or(*of);
                        bind(&mut file, before, chord, before != *of)?;
                    }
                }
                for chord in default.bound(*of) {
                    bind(&mut file, *of, chord, true)?;
                }
            }
        }
        Ok(file.to_string())
    }
}

/// Changes a value but keeps the comment after it.
fn set(file: &mut DocumentMut, key: &str, mut to: Value) {
    if let Some(old) = file.get(key).and_then(Item::as_value) {
        *to.decor_mut() = old.decor().clone();
    }
    file[key] = Item::Value(to);
}

fn rename(file: &mut DocumentMut) -> Result<&mut dyn TableLike> {
    file.entry("rename")
        .or_insert_with(|| value(InlineTable::new()))
        .as_table_like_mut()
        .context("rename isn't a table")
}

fn bind(file: &mut DocumentMut, to: Bound, chord: &Chord, on: bool) -> Result<()> {
    let binding = chord.to_binding()?;
    let mut table = file
        .entry("key_bindings")
        .or_insert_with(|| {
            let mut table = Table::new();
            table.set_implicit(true);
            Item::Table(table)
        })
        .as_table_like_mut()
        .context("key_bindings isn't a table")?;
    if let Some(name) = to.table() {
        table = table
            .entry(name)
            .or_insert_with(|| Item::Table(Table::new()))
            .as_table_like_mut()
            .with_context(|| format!("key_bindings.{name} isn't a table"))?;
    }
    // One entry can bind several keys, of which the others stay bound.
    let entries: Vec<(String, String)> = (table.iter())
        .filter_map(|(keys, name)| Some((keys.to_owned(), name.as_str()?.to_owned())))
        .collect();
    let mut comments = None;
    for (keys, name) in entries {
        let is_this = |key: &&str| Chord::parse(key).is_ok_and(|other| other == *chord);
        if !keys.split_whitespace().any(|key| is_this(&key)) {
            continue;
        }
        let around = Comments::take(table, &keys);
        let others: Vec<_> = (keys.split_whitespace())
            .filter(|key| !is_this(key))
            .collect();
        let others = others.join(" ");
        if others.is_empty() {
            comments = Some(around);
        } else if !table.contains_key(&others) {
            around.insert(table, &others, &name);
        }
    }
    let comments = comments.unwrap_or_default();
    let default = Config::default().bound_to(to, chord);
    if on && (default != Some(to) || !comments.is_empty()) {
        comments.insert(table, &binding, to.name());
    } else if !on && default.is_some() {
        comments.insert(table, &binding, "");
    }
    Ok(())
}

/// What's written above and after an entry, which moves along with it.
#[derive(Default)]
struct Comments {
    above: Option<Decor>,
    after: Option<Decor>,
}

impl Comments {
    fn take(table: &mut dyn TableLike, key: &str) -> Self {
        let above = table.key(key).map(|key| key.leaf_decor().clone());
        let entry = table.remove(key);
        let after = (entry.as_ref().and_then(Item::as_value)).map(|value| value.decor().clone());
        Self { above, after }
    }

    fn is_empty(&self) -> bool {
        let has = |text: Option<&RawString>| {
            (text.and_then(RawString::as_str)).is_some_and(|text| text.contains('#'))
        };
        ![&self.above, &self.after]
            .into_iter()
            .flatten()
            .any(|decor| has(decor.prefix()) || has(decor.suffix()))
    }

    fn insert(self, table: &mut dyn TableLike, key: &str, name: &str) {
        let mut to = Value::from(name);
        if let Some(after) = self.after {
            *to.decor_mut() = after;
        }
        table.insert(key, Item::Value(to));
        if let (Some(above), Some(mut key)) = (self.above, table.key_mut(key)) {
            *key.leaf_decor_mut() = above;
        }
    }
}

fn read(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error).with_context(|| format!("couldn't read {}", path.display())),
    }
}

/// Replaces the file at once, so bawa never reads half of it, unless it isn't
/// what it `was` anymore. A config that's a link into someone's dotfiles stays
/// one.
fn write(path: &Path, was: &str, text: &str) -> Result<bool> {
    let failed = || format!("couldn't write {}", path.display());
    if path.is_symlink() && !path.exists() {
        return Err(anyhow!("it links to a file that doesn't exist")).with_context(failed);
    }
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let folder = path.parent().context("it's not in a folder")?;
    fs::create_dir_all(folder).with_context(failed)?;
    let permissions = path.metadata().ok().map(|file| file.permissions());
    if permissions.as_ref().is_some_and(|file| file.readonly()) {
        return Err(anyhow!("it's read-only")).with_context(failed);
    }
    let staged = folder.join(format!(".config-{:016x}.tmp", fastrand::u64(..)));
    let result: Result<bool> = (|| {
        fs::write(&staged, text)?;
        if let Some(permissions) = permissions {
            fs::set_permissions(&staged, permissions)?;
        }
        if read(&path)? != was {
            return Ok(false);
        }
        fs::rename(&staged, &path)?;
        Ok(true)
    })();
    if !matches!(result, Ok(true)) {
        let _ = fs::remove_file(&staged);
    }
    result.with_context(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Command, Window, WindowCommand};

    fn chord(text: &str) -> Chord {
        Chord::parse(text).unwrap()
    }

    fn keys(config: &Config, of: Bound) -> Vec<String> {
        config.bound(of).iter().map(ToString::to_string).collect()
    }

    const LOAD: Bound = Bound::Command(Command::LoadSaveFile);

    #[test]
    fn what_isnt_changed_stays() {
        let text =
            "# mine\nhide_extensions = false # shorter\n\n[theme]\ntitle = { fg = \"Red\" }\n";
        let changed = Change::HideExtensions(true).apply(text).unwrap();
        assert_eq!(changed, text.replace("false", "true"));
        // Also to a file that isn't there yet.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bawa/config.toml");
        let config = Change::RenameEmpty(Some(RenameEmpty::DotExt))
            .save_to(&path)
            .unwrap();
        assert_eq!(config.rename_empty, Some(RenameEmpty::DotExt));
        let config = Change::RenameCursor(RenameCursor::End)
            .save_to(&path)
            .unwrap();
        assert_eq!(config.rename_empty, Some(RenameEmpty::DotExt));
        assert_eq!(config.rename_cursor, RenameCursor::End);
        let config = Change::RenameEmpty(None).save_to(&path).unwrap();
        assert_eq!(config.rename_empty, None);
        // A mistake in it is for its owner to fix.
        fs::write(&path, "hide_extensions = maybe").unwrap();
        assert!(Change::HideExtensions(true).save_to(&path).is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "hide_extensions = maybe"
        );
    }

    #[test]
    fn a_key_does_one_thing() {
        let text = "[key_bindings]\n\"x ctrl-x\" = \"load_save_file\" # both\n\"f\" = \"\"\n";
        let start = Config::parse(text).unwrap();
        assert_eq!(keys(&start, LOAD), ["X", "Ctrl+X"]);
        // Take one of the two for something else.
        let rename = Bound::Command(Command::Rename);
        let changed = Change::Bind(rename, chord("x")).apply(text).unwrap();
        let config = Config::parse(&changed).unwrap();
        assert_eq!(keys(&config, LOAD), ["Ctrl+X"]);
        assert_eq!(keys(&config, rename), ["R", "X"]);
        // And back to how it was without a config.
        let changed = Change::Reset(LOAD).apply(&changed).unwrap();
        let changed = Change::Reset(rename).apply(&changed).unwrap();
        let config = Config::parse(&changed).unwrap();
        assert_eq!(keys(&config, LOAD), ["F"]);
        assert_eq!(keys(&config, rename), ["R"]);
        assert!(!changed.contains(" = "), "{changed}");
        // Resetting takes a key back that something else has now.
        let mark = Bound::Command(Command::MarkEntry);
        let taken = Change::Bind(mark, chord("f")).apply("").unwrap();
        assert!(keys(&Config::parse(&taken).unwrap(), LOAD).is_empty());
        let back = Config::parse(&Change::Reset(LOAD).apply(&taken).unwrap()).unwrap();
        assert_eq!(
            (keys(&back, LOAD), keys(&back, mark)),
            (vec!["F".into()], vec!["Space".into()])
        );
        let unbound = Change::Unbind(LOAD, chord("f")).apply("").unwrap();
        assert!(keys(&Config::parse(&unbound).unwrap(), LOAD).is_empty());
    }

    #[test]
    fn windows_and_answers_have_keys_of_their_own() {
        let create = Bound::Window(Window::Profiles, WindowCommand::Create);
        let text = Change::Bind(create, chord("n")).apply("").unwrap();
        let text = Change::Bind(Bound::Answer(true), chord("j"))
            .apply(&text)
            .unwrap();
        let config = Config::parse(&text).unwrap();
        assert_eq!(keys(&config, create), ["C", "N"]);
        assert_eq!(
            keys(&config, Bound::Window(Window::Games, WindowCommand::Create)),
            ["C"]
        );
        assert_eq!(keys(&config, Bound::Answer(true)), ["Y", "Enter", "J"]);
        assert_eq!(config.command(&chord("j")), Some(Command::OnDown));
        assert!(text.contains("[key_bindings.profile_selection]"), "{text}");
    }

    #[test]
    fn keys_are_written_as_bawa_reads_them() {
        for text in [
            "G",
            "ctrl-f",
            "alt-F",
            "shift-down",
            "space",
            "esc",
            "f1",
            "/",
            "ctrl-alt-pageup",
        ] {
            assert_eq!(chord(text).to_binding().unwrap(), text);
        }
        for key in ["-", "ä", "printscreen"] {
            assert!(
                Chord::new(key, false, false, false).to_binding().is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn comments_stay_with_their_keys() {
        let text = "[key_bindings]\n# quick\n\"x ctrl-x\" = \"load_save_file\" # both\n\n\
                    # mine\nz = \"quit\"\n";
        let changed = Change::Unbind(LOAD, chord("x")).apply(text).unwrap();
        assert!(
            changed.contains("# quick\nctrl-x = \"load_save_file\" # both\n"),
            "{changed}"
        );
        let folds = Bound::Command(Command::CloseAllFolds);
        let changed = Change::Bind(folds, chord("z")).apply(text).unwrap();
        assert!(
            changed.contains("# mine\nz = \"close_all_folds\"\n"),
            "{changed}"
        );
    }

    #[test]
    fn a_key_that_was_bound_twice_leaves_the_other_entry_alone() {
        let text = "[key_bindings]\n\"x y\" = \"rename\"\ny = \"delete_file\"\n";
        let rename = Bound::Command(Command::Rename);
        let changed = Change::Unbind(rename, chord("x")).apply(text).unwrap();
        assert_eq!(changed, "[key_bindings]\ny = \"delete_file\"\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_nothing_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::os::unix::fs::symlink(dir.path().join("gone.toml"), &path).unwrap();
        assert!(Change::AutoMark(true).save_to(&path).is_err());
        assert!(path.is_symlink());
    }

    #[test]
    fn someone_elses_change_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "icons = false\n").unwrap();
        assert!(!write(&path, "", "new").unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "icons = false\n");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
