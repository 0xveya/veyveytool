//! A browser source that needs no listener or network permissions.
use crate::{Design, Scene};
use anyhow::{Context, Result};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::Duration,
};
use tempfile::NamedTempFile;

/// How soon to try again while something else has the file open. OBS reads it
/// four times a second, and on Windows it can't be replaced meanwhile.
const AGAIN: Duration = Duration::from_millis(20);
const TRIES: u32 = 15;
/// After that, or if it failed for another reason.
const LATER: Duration = Duration::from_secs(1);

/// The built-in designs share one stable path. Imported HTML stays behind
/// the server's origin and sandbox boundaries. A thread of its own writes it,
/// which ends when this is dropped and the last state is written.
pub struct Local {
    folder: PathBuf,
    last: Option<(Scene, Design)>,
    shared: Arc<Shared>,
    writer: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    /// Only the newest is worth writing.
    next: Option<(Scene, Design)>,
    problem: Option<String>,
    is_over: bool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Local {
    pub fn new(folder: PathBuf, design: &Design) -> Result<Self> {
        fs::create_dir_all(&folder)?;
        let mut files = Files {
            folder: folder.clone(),
            bar: design.id == "bar",
            has_page: false,
        };
        let shared = Arc::new(Shared::default());
        // Here, so that it's there when someone opens it right away. If not,
        // it's written with the first state.
        if let Err(error) = files.write_page() {
            shared.state().problem = Some(format!("{error:#}"));
        }
        let writer = std::thread::Builder::new()
            .name("veyveytool-overlay".into())
            .spawn({
                let shared = shared.clone();
                move || files.follow(&shared)
            })?;
        Ok(Self {
            folder,
            last: None,
            shared,
            writer: Some(writer),
        })
    }

    pub fn path(&self) -> PathBuf {
        self.folder.join("overlay.html")
    }

    /// Why the files aren't up to date.
    pub fn problem(&self) -> Option<String> {
        self.shared.state().problem.clone()
    }

    /// Replace the snapshot only on a visible change, at most once per
    /// second for the clock. Designs that need the server are left out.
    pub fn show(&mut self, scene: Scene, design: &Design) {
        let is_same = |(old, look): &(Scene, Design)| *old == scene && look == design;
        if !design.is_own() || self.last.as_ref().is_some_and(is_same) {
            return;
        }
        let next = (scene, design.clone());
        self.last = Some(next.clone());
        self.shared.state().next = Some(next);
        self.shared.changed.notify_one();
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        self.shared.state().is_over = true;
        self.shared.changed.notify_one();
        // Another one may write the same files next.
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

struct Files {
    folder: PathBuf,
    bar: bool,
    /// Whether the page for this kind of design was written.
    has_page: bool,
}

impl Files {
    /// Writes what is new until it's over. What couldn't be written is tried
    /// again, unless there is something newer.
    fn follow(&mut self, shared: &Shared) {
        let mut state = shared.state();
        let mut tries = 0;
        loop {
            let Some((scene, design)) = state.next.take() else {
                if state.is_over {
                    return;
                }
                let waited = shared.changed.wait(state);
                state = waited.unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            drop(state);
            let written = self.write(&scene, &design);
            state = shared.state();
            let Err(error) = written else {
                tries = 0;
                state.problem = None;
                continue;
            };
            tries += 1;
            let is_brief = is_in_use(&error) && tries < TRIES;
            if !is_brief {
                state.problem = Some(format!("{error:#}"));
            }
            if state.is_over {
                return;
            }
            if state.next.is_none() {
                state.next = Some((scene, design));
            }
            let wait = if is_brief { AGAIN } else { LATER };
            let waited = shared.changed.wait_timeout(state, wait);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn write_page(&mut self) -> Result<()> {
        let html = if self.bar {
            include_str!("../web/bar.html")
        } else {
            include_str!("../web/list.html")
        };
        let font =
            BASE64_STANDARD.encode(include_bytes!("../web/fonts/FontdinerSwanky-Regular.ttf"));
        let head = format!(
            r#"<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'self' file: 'unsafe-inline'; style-src 'unsafe-inline'; font-src data:">
            <script>const isBar = {};
{}
{}</script>"#,
            self.bar,
            include_str!("../web/local.js"),
            include_str!("../web/colors.js"),
        );
        let html = html
            .replace(
                "/fonts/fontdiner-swanky.ttf",
                &format!("data:font/ttf;base64,{font}"),
            )
            .replace("<title>", &format!("{head}<title>"));
        replace(&self.folder.join("overlay.html"), html.as_bytes())?;
        self.has_page = true;
        Ok(())
    }

    /// Never puts user text in the HTML.
    fn write(&mut self, scene: &Scene, design: &Design) -> Result<()> {
        let bar = design.id == "bar";
        if self.bar != bar || !self.has_page {
            (self.bar, self.has_page) = (bar, false);
            self.write_page()?;
        }
        let style = design.whole_style();
        let data = serde_json::json!({"scene": scene, "style": style});
        let revision = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let script = format!("showRun({bar},\"{revision}\",{data});");
        replace(&self.folder.join("run.js"), script.as_bytes())
    }
}

/// Whether someone else has the file open, which doesn't take long.
fn is_in_use(error: &anyhow::Error) -> bool {
    /// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
    const IN_USE: [i32; 2] = [32, 33];
    error.downcast_ref::<io::Error>().is_some_and(|error| {
        error.kind() == io::ErrorKind::PermissionDenied
            || (cfg!(windows)
                && error
                    .raw_os_error()
                    .is_some_and(|code| IN_USE.contains(&code)))
    })
}

fn replace(path: &Path, content: &[u8]) -> Result<()> {
    let mut file = NamedTempFile::new_in(path.parent().context("Missing overlay folder")?)?;
    file.write_all(content)?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FIRST, Library};

    /// The snapshot once it has this in it, or what it has after a while.
    fn data(folder: &Path, part: &str) -> String {
        for _ in 0..300 {
            let data = fs::read_to_string(folder.join("run.js")).unwrap_or_default();
            if data.contains(part) {
                return data;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::read_to_string(folder.join("run.js")).unwrap_or_default()
    }

    fn scene(hits: u32) -> Scene {
        Scene {
            run: "</script>\n\"".into(),
            hits,
            ..Scene::default()
        }
    }

    #[test]
    fn one_path_follows_the_design_and_keeps_the_last_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path());
        let pink = library.get(FIRST).unwrap();
        let mut local = Local::new(dir.path().into(), &pink).unwrap();
        let path = local.path();
        let scene = scene(9);
        local.show(scene.clone(), &pink);
        let first = data(dir.path(), r#""hits":9"#);
        assert!(first.contains(r#""hits":9"#));
        assert!(!fs::read_to_string(&path).unwrap().contains(&scene.run));
        local.show(scene.clone(), &pink);
        assert!(local.shared.state().next.is_none());
        local.show(scene, &library.get("bar").unwrap());
        // The last state is written before it ends.
        drop(local);
        assert!(
            fs::read_to_string(path)
                .unwrap()
                .contains("const isBar = true")
        );
        let last = fs::read_to_string(dir.path().join("run.js")).unwrap();
        assert!(last.starts_with("showRun(true,"));
    }

    #[test]
    fn a_failed_write_is_told_and_made_up_for() {
        let dir = tempfile::tempdir().unwrap();
        let pink = Library::new(dir.path()).get(FIRST).unwrap();
        let mut local = Local::new(dir.path().into(), &pink).unwrap();
        // Nothing can take the place of a folder with something in it.
        let snapshot = dir.path().join("run.js");
        fs::create_dir_all(snapshot.join("in the way")).unwrap();
        local.show(scene(1), &pink);
        let wait = |is_done: &dyn Fn() -> bool| {
            (0..300).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                is_done()
            })
        };
        assert!(wait(&|| local.problem().is_some()));
        local.show(scene(2), &pink);
        fs::remove_dir_all(&snapshot).unwrap();
        assert!(data(dir.path(), r#""hits":2"#).contains(r#""hits":2"#));
        assert!(wait(&|| local.problem().is_none()));
    }

    /// The way OBS may have it open.
    #[cfg(windows)]
    #[test]
    fn a_reader_only_delays_the_next_snapshot() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let pink = Library::new(dir.path()).get(FIRST).unwrap();
        let mut local = Local::new(dir.path().into(), &pink).unwrap();
        local.show(scene(1), &pink);
        assert!(data(dir.path(), r#""hits":1"#).contains(r#""hits":1"#));
        const FILE_SHARE_READ: u32 = 1;
        let open = (fs::OpenOptions::new().read(true))
            .share_mode(FILE_SHARE_READ)
            .open(dir.path().join("run.js"))
            .unwrap();
        local.show(scene(2), &pink);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(local.problem(), None);
        assert!(!data(dir.path(), "showRun").contains(r#""hits":2"#));
        drop(open);
        assert!(data(dir.path(), r#""hits":2"#).contains(r#""hits":2"#));
        assert_eq!(local.problem(), None);
    }
}
