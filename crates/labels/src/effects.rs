//! Lists that say what the special effects of a game are, such as
//! `105602,Greatweapon Sleep`. They come from a file of the player and stand
//! behind the names given by hand.
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// What each effect of a game is called.
pub type List = BTreeMap<i64, String>;

/// The lists of all games.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lists(HashMap<String, List>);

/// Reads the lines that begin with a number and go on with a name after a
/// comma, semicolon, tab, colon or space. Everything else, such as a line of
/// headings, is left out.
pub fn read(text: &str) -> Result<List> {
    let mut list = List::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim().trim_start_matches('"');
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let (id, name) = line.split_at(digits);
        let name = name.trim_start_matches('"');
        let Some(name) = name.strip_prefix([',', ';', '\t', ':', ' ']) else {
            continue;
        };
        let name = match name.trim().strip_prefix('"') {
            // A quote within quotes is written twice.
            Some(quoted) => (quoted.strip_suffix('"').unwrap_or(quoted)).replace("\"\"", "\""),
            None => name.trim().to_owned(),
        };
        let name: String = name.chars().filter(|c| !c.is_control()).collect();
        if let Ok(id) = id.parse()
            && !name.is_empty()
        {
            list.entry(id).or_insert(name);
        }
    }
    ensure!(!list.is_empty(), "It has no lines such as 1234,Name");
    Ok(list)
}

fn path(dir: &Path, game: &str) -> PathBuf {
    dir.join(format!("{game}.csv"))
}

/// Keeps `list` for the next start, or removes the one there is.
pub fn save(dir: &Path, game: &str, list: Option<&List>) -> Result<()> {
    let path = path(dir, game);
    let Some(list) = list else {
        return match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(error).with_context(|| format!("Remove {}", path.display()))
            }
            _ => Ok(()),
        };
    };
    std::fs::create_dir_all(dir)?;
    let mut text = String::from("ID,Name\n");
    for (id, name) in list {
        text.push_str(&format!("{id},\"{}\"\n", name.replace('"', "\"\"")));
    }
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(&path)
        .with_context(|| format!("Write {}", path.display()))?;
    Ok(())
}

impl Lists {
    /// The lists kept in `dir` for `games`. One that can't be read is left out
    /// and told of.
    pub fn load(dir: &Path, games: &[&str]) -> (Self, Option<anyhow::Error>) {
        let (mut lists, mut problem) = (Self::default(), None);
        for game in games {
            let path = path(dir, game);
            let list = match std::fs::read_to_string(&path) {
                Ok(text) => read(&text),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => Err(error.into()),
            };
            match list.with_context(|| format!("Read {}", path.display())) {
                Ok(list) => lists.put(game, Some(list)),
                Err(error) => problem = Some(error),
            }
        }
        (lists, problem)
    }

    pub fn put(&mut self, game: &str, list: Option<List>) {
        match list {
            Some(list) => self.0.insert(game.to_owned(), list),
            None => self.0.remove(game),
        };
    }

    pub fn get(&self, game: &str) -> Option<&List> {
        self.0.get(game)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_ways_lists_are_written() {
        let text = "\u{feff}ID,Name\r\n12,One, two\r\n13;Three\n14\tFour\n15 Five\n\
                    \"16\",\"Says \"\"six\"\"\"\n12,Again\n17,\nnothing\n-1,Below\n18: Eight";
        let list = read(text).unwrap();
        let expected = [
            (12, "One, two"),
            (13, "Three"),
            (14, "Four"),
            (15, "Five"),
            (16, "Says \"six\""),
            (18, "Eight"),
        ];
        let expected = expected.map(|(id, name)| (id, name.to_owned()));
        assert_eq!(list, List::from(expected));
        assert!(read("ID,Name\nnothing").is_err());
    }

    #[test]
    fn a_list_is_kept_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let list = read("7,a \"quoted\", name\n8,夜").unwrap();
        save(dir.path(), "er", Some(&list)).unwrap();
        let (lists, problem) = Lists::load(dir.path(), &["dsr", "er"]);
        assert!(problem.is_none());
        assert_eq!(lists.get("er"), Some(&list));
        assert_eq!(lists.get("dsr"), None);

        std::fs::write(dir.path().join("dsr.csv"), "nothing").unwrap();
        let (lists, problem) = Lists::load(dir.path(), &["dsr", "er"]);
        assert!(problem.is_some() && lists.get("er").is_some());

        save(dir.path(), "er", None).unwrap();
        save(dir.path(), "er", None).unwrap();
        assert_eq!(Lists::load(dir.path(), &["er"]).0, Lists::default());
    }
}
