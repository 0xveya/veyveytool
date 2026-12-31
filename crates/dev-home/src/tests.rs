use super::*;
use veyveytool_storage::Storage;

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A user's folders, and where a dev run of theirs would be.
struct User {
    dir: tempfile::TempDir,
}

impl User {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let user = Self { dir };
        write(&user.own(Kind::Config, "veyveytool/sidebar.toml"), "mine");
        user
    }

    fn own(&self, kind: Kind, path: &str) -> PathBuf {
        kind.within(&self.dir.path().join("user")).join(path)
    }

    fn home(&self) -> PathBuf {
        self.dir.path().join("work/.dev")
    }

    fn copied(&self, kind: Kind, path: &str) -> PathBuf {
        kind.within(&self.home()).join(path)
    }

    /// Whether a copy was made.
    fn prepare(&self, start: Start) -> Result<bool> {
        Ok(self.prepare_with(start, LARGE)? != Prepared::Kept)
    }

    fn prepare_with(&self, start: Start, large: u64) -> Result<Prepared> {
        let own = self.dir.path().join("user");
        prepare_from(&self.home(), start, |kind| Some(kind.within(&own)), large)
    }
}

const FRESH: Start = Start {
    fresh: true,
    empty: false,
};

#[test]
fn a_copy_can_be_changed_until_a_fresh_one_is_asked_for() {
    let user = User::new();
    write(&user.own(Kind::State, "bawa/DSR/Any%/Taurus"), "save");
    write(&user.own(Kind::Config, "bawa/config.toml"), "keys");
    let settings = "veyveytool/sidebar.toml";
    let read = |path: PathBuf| fs::read_to_string(path).unwrap();

    assert!(user.prepare(Start::default()).unwrap());
    let copy = user.copied(Kind::Config, settings);
    assert_eq!(read(copy.clone()), "mine");
    assert_eq!(
        read(user.copied(Kind::State, "bawa/DSR/Any%/Taurus")),
        "save"
    );
    assert_eq!(read(user.copied(Kind::Config, "bawa/config.toml")), "keys");

    fs::write(&copy, "tried").unwrap();
    assert!(!user.prepare(Start::default()).unwrap(), "it's there");
    assert_eq!(read(copy.clone()), "tried");
    assert_eq!(read(user.own(Kind::Config, settings)), "mine");

    assert!(user.prepare(FRESH).unwrap());
    assert_eq!(read(copy), "mine");
}

#[test]
fn an_open_database_is_copied_with_what_was_written_last() {
    let user = User::new();
    let folder = user.own(Kind::Data, "veyveytool");
    let open = Storage::open(&folder, None).unwrap();
    let names = [("c2130".to_owned(), "Morgott".to_owned())];
    let list = &veyveytool_storage::ICONS;
    let value = |names: &[(String, String)]| {
        let entries: Vec<_> = (names.iter())
            .map(|(key, name)| serde_json::json!({ "key": key, "name": name }))
            .collect();
        serde_json::json!({ "entries": entries })
    };
    open.load_list::<serde_json::Value>(list).unwrap();
    open.save_list(list, &value(&names)).unwrap();
    write(&folder.join("backups/old.sqlite"), "not a database");

    user.prepare(Start::default()).unwrap();
    let copy = user.copied(Kind::Data, "veyveytool");
    let files: Vec<_> = fs::read_dir(&copy)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(!files.iter().any(|name| name == "backups"), "{files:?}");
    let copied = Storage::open(&copy, None).unwrap();
    assert_eq!(
        copied.load_list::<serde_json::Value>(list).unwrap(),
        open.load_list::<serde_json::Value>(list).unwrap()
    );
}

#[test]
fn many_saves_are_left_out_where_copies_need_space() {
    let user = User::new();
    let saves = user.own(Kind::State, "bawa");
    let save = saves.join("DSR/Any%/Taurus");
    write(&save, &"save".repeat(5000));
    let is_free = veyveytool_clone::is_free(&save, user.dir.path());
    let prepared = user.prepare_with(Start::default(), 1000).unwrap();
    let without = (!is_free).then_some(saves);
    assert_eq!(prepared, Prepared::Made { without });
    assert_eq!(user.copied(Kind::State, "bawa").exists(), is_free);
    assert!(
        user.copied(Kind::Config, "veyveytool/sidebar.toml")
            .exists()
    );

    let prepared = user.prepare_with(FRESH, 1 << 20).unwrap();
    assert_eq!(prepared, Prepared::Made { without: None });
    assert!(user.copied(Kind::State, "bawa").exists());
}

#[test]
fn an_empty_one_has_nothing_of_the_user() {
    let user = User::new();
    let start = Start {
        empty: true,
        ..Start::default()
    };
    assert!(user.prepare(start).unwrap());
    let files: Vec<_> = fs::read_dir(user.home()).unwrap().collect();
    assert_eq!(files.len(), 1, "only .gitignore: {files:?}");
    assert!(user.prepare(start).is_err(), "it could have changes by now");
}

#[test]
fn a_folder_with_something_else_in_it_is_never_replaced() {
    let user = User::new();
    let theirs = user.home().join("important");
    write(&theirs, "text");
    for start in [Start::default(), FRESH] {
        assert!(user.prepare(start).is_err());
        assert!(theirs.exists());
    }
}

#[cfg(unix)]
#[test]
fn a_link_becomes_a_file_of_its_own_and_loops_leave_nothing_behind() {
    let user = User::new();
    let dotfile = user.dir.path().join("dotfiles/init.lua");
    write(&dotfile, "mine");
    let link = user.own(Kind::Config, "veyveytool/init.lua");
    std::os::unix::fs::symlink(&dotfile, &link).unwrap();
    std::os::unix::fs::symlink("nowhere", link.with_file_name("dead")).unwrap();
    user.prepare(Start::default()).unwrap();
    fs::write(user.copied(Kind::Config, "veyveytool/init.lua"), "tried").unwrap();
    assert_eq!(fs::read_to_string(&dotfile).unwrap(), "mine");

    std::os::unix::fs::symlink(".", link.with_file_name("loop")).unwrap();
    assert!(user.prepare(FRESH).is_err());
    let left: Vec<_> = fs::read_dir(user.home().parent().unwrap())
        .unwrap()
        .collect();
    assert_eq!(left.len(), 1, "only the first copy: {left:?}");
    assert!(user.copied(Kind::Config, "veyveytool/init.lua").exists());
}
