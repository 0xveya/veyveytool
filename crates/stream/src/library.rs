use crate::Feed;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
};

/// No design needs more than this.
const MOST_FILES: usize = 500;
const MOST_BYTES: u64 = 200 << 20;
const MOST_SEEN: usize = 20_000;
const DEEPEST: usize = 6;

/// The files a page can use, with what they are.
const KINDS: [(&str, &str); 23] = [
    ("html", "text/html; charset=utf-8"),
    ("htm", "text/html; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("png", "image/png"),
    ("apng", "image/apng"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
    ("svg", "image/svg+xml"),
    ("ico", "image/x-icon"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
    ("webm", "video/webm"),
    ("mp4", "video/mp4"),
    ("mp3", "audio/mpeg"),
    ("ogg", "audio/ogg"),
    ("wav", "audio/wav"),
];

pub(crate) fn kind(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?;
    (KINDS.iter())
        .find(|(known, _)| extension.eq_ignore_ascii_case(known))
        .map(|(_, kind)| *kind)
}

/// A page to show on stream.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Design {
    /// Not in the file: it's the folder's name.
    #[serde(skip)]
    pub id: String,
    pub name: String,
    pub feed: Feed,
    /// The page's path in the design's files, empty for our own.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub page: String,
    /// The settings for its looks, as its feed knows them.
    #[serde(default)]
    pub style: Value,
    /// Goes up when its files change, so that open pages load them again.
    #[serde(default)]
    pub version: u32,
}

impl Design {
    pub fn is_own(&self) -> bool {
        self.page.is_empty()
    }

    /// All settings of one of ours as they are at first. Nothing is known
    /// about those of others.
    pub fn first_style(&self) -> Value {
        (OWN.iter().find(|own| self.is_own() && own.id == self.id))
            .and_then(|own| serde_json::from_str(own.style).ok())
            .unwrap_or(Value::Null)
    }

    /// The colors of one of ours where none are chosen.
    pub fn first_colors(&self) -> Option<Colors> {
        (OWN.iter())
            .find(|own| self.is_own() && own.id == self.id)
            .map(|own| own.colors)
    }

    /// The settings a page gets: the first ones where nothing else is chosen.
    pub fn whole_style(&self) -> Value {
        let mut style = self.first_style();
        match (&mut style, &self.style) {
            (Value::Object(style), Value::Object(chosen)) => {
                style.extend(
                    chosen
                        .iter()
                        .map(|(key, value)| (key.clone(), value.clone())),
                );
                Value::from(std::mem::take(style))
            }
            (Value::Object(_), _) => style,
            _ => self.style.clone(),
        }
    }
}

struct Own {
    id: &'static str,
    name: &'static str,
    html: &'static str,
    /// All of its settings, as they are at first.
    style: &'static str,
    /// What its empty colors are.
    colors: Colors,
}

/// The colors a design has as long as none are chosen, as `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub accent: &'static str,
    pub back: &'static str,
    pub hit: &'static str,
    pub clean: &'static str,
    /// These two can't be chosen. The current split's is behind it.
    pub text: &'static str,
    pub now: &'static str,
}

const fn colors([accent, back, hit, clean, text, now]: [&'static str; 6]) -> Colors {
    Colors {
        accent,
        back,
        hit,
        clean,
        text,
        now,
    }
}

const LIST: &str = include_str!("../web/list.html");

/// Those that come with the app.
const OWN: [Own; 6] = [
    Own {
        id: "pink",
        name: "Pink",
        html: LIST,
        style: r#"{"theme": "pink", "accent": "", "back": "", "hit": "", "clean": "",
            "font": "", "size": 20, "plate": 86, "rows": 12, "areas": "off", "bar": true,
            "title": true, "attempts": true, "ahead": true, "best": true, "time": true,
            "finished": true, "side": "left", "round": 10, "css": ""}"#,
        colors: colors([
            "#ff0099", "#22061a", "#ff6a4d", "#ff80cc", "#ffb8e0", "#c20074",
        ]),
    },
    Own {
        id: "classic",
        name: "Classic",
        html: LIST,
        style: r#"{"theme": "classic", "accent": "", "back": "", "hit": "", "clean": "",
            "font": "", "size": 20, "plate": 86, "rows": 12, "areas": "off", "bar": true,
            "title": true, "attempts": true, "ahead": true, "best": true, "time": true,
            "finished": true, "side": "left", "round": 10, "css": ""}"#,
        colors: colors([
            "#d8d8d8", "#0e100e", "#ff6b5e", "#4fe06c", "#f4f4f4", "#0b6b22",
        ]),
    },
    Own {
        id: "autohitcounter",
        name: "AutoHitCounter",
        html: LIST,
        style: r#"{"theme": "autohitcounter", "accent": "", "back": "", "hit": "", "clean": "",
            "font": "", "size": 16, "plate": 90, "rows": 14, "areas": "fold", "bar": false,
            "title": false, "attempts": true, "ahead": true, "best": true, "time": true,
            "finished": true, "side": "left", "round": 0, "css": ""}"#,
        colors: colors([
            "#c47fd4", "#101010", "#ff4c4c", "#00cc66", "#e0e0e0", "#0f2219",
        ]),
    },
    Own {
        id: "peeporun",
        name: "peepoRun",
        html: LIST,
        style: r#"{"theme": "peeporun", "accent": "", "back": "", "hit": "", "clean": "",
            "font": "", "size": 16, "plate": 72, "rows": 0, "areas": "off", "bar": false,
            "title": true, "attempts": false, "ahead": false, "best": true, "time": false,
            "finished": true, "side": "left", "round": 10, "css": ""}"#,
        colors: colors([
            "#ffd400", "#141414", "#ff5f5f", "#5fd75f", "#e4e4e4", "#7fdf7f",
        ]),
    },
    Own {
        id: "splits",
        name: "Splits",
        html: LIST,
        style: r#"{"theme": "splits", "accent": "", "back": "", "hit": "", "clean": "",
            "font": "", "size": 20, "plate": 78, "rows": 12, "areas": "headings", "bar": false,
            "title": true, "attempts": true, "ahead": false, "best": true, "time": false,
            "finished": true, "side": "left", "round": 10, "css": ""}"#,
        colors: colors([
            "#f5a3c7", "#100e10", "#ff7a66", "#8fd6a4", "#c9c4cc", "#302e31",
        ]),
    },
    Own {
        id: "bar",
        name: "Bar",
        html: include_str!("../web/bar.html"),
        style: r#"{"accent": "", "back": "", "hit": "", "clean": "",
            "font": "", "size": 24, "plate": 78,
            "attempts": true, "best": true, "time": false, "side": "full", "round": 10, "css": ""}"#,
        colors: colors([
            "#f5a3c7", "#100e10", "#ff7a66", "#8fd6a4", "#ffffff", "#302e31",
        ]),
    },
];

/// Fonts that our designs can use, whatever is installed.
const FONTS: [(&str, &[u8]); 1] = [(
    "fonts/fontdiner-swanky.ttf",
    include_bytes!("../web/fonts/FontdinerSwanky-Regular.ttf"),
)];

/// Used if the chosen design is gone.
pub const FIRST: &str = OWN[0].id;

/// The designs, each in a folder of its own.
#[derive(Clone, Debug)]
pub struct Library {
    folder: PathBuf,
}

impl Library {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    /// Ours first, then the others by name. One that can't be read is left
    /// out.
    pub fn list(&self) -> Vec<Design> {
        let ours = OWN.iter().filter_map(|own| self.get(own.id).ok());
        let is_ours = |id: &str| OWN.iter().any(|own| own.id == id);
        let mut others: Vec<_> = (fs::read_dir(&self.folder).into_iter().flatten())
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|id| !is_ours(id))
            .filter_map(|id| self.get(&id).ok())
            .collect();
        others.sort_by_key(|design| (design.name.to_lowercase(), design.id.clone()));
        ours.chain(others).collect()
    }

    pub fn get(&self, id: &str) -> Result<Design> {
        ensure!(is_id(id), "there's no design {id:?}");
        let own = OWN.iter().find(|own| own.id == id);
        let saved = match fs::read(self.folder.join(id).join("design.json")) {
            Ok(saved) => Some(serde_json::from_slice(&saved)),
            Err(_) => None,
        };
        let mut design = match (saved, own) {
            (Some(Ok(design)), None) => design,
            (saved, Some(own)) => {
                let saved: Design = saved.and_then(Result::ok).unwrap_or_default();
                Design {
                    name: own.name.into(),
                    feed: Feed::Own,
                    page: String::new(),
                    ..saved
                }
            }
            (Some(Err(error)), None) => {
                return Err(error).with_context(|| format!("the design {id:?} can't be read"));
            }
            (None, None) => bail!("there's no design {id:?}"),
        };
        id.clone_into(&mut design.id);
        Ok(design)
    }

    /// Copies a page with the files it uses out of `folder`. A design with the
    /// same name and feed is replaced.
    pub fn add(
        &self,
        name: &str,
        feed: Feed,
        folder: &Path,
        page: &Path,
        style: Value,
    ) -> Result<Design> {
        let name = name.trim();
        ensure!(!name.is_empty(), "the design needs a name");
        let files = used(folder, page, feed, &style)?;
        let old = (self.list().into_iter())
            .find(|design| !design.is_own() && design.name == name && design.feed == feed);
        let design = Design {
            id: old
                .as_ref()
                .map_or_else(|| self.free(name), |old| old.id.clone()),
            name: name.into(),
            feed,
            page: slashes(page)?,
            style,
            version: old.map_or(0, |old| old.version + 1),
        };
        fs::create_dir_all(&self.folder)?;
        // Complete or not at all.
        let new = tempfile::Builder::new()
            .prefix(".new-")
            .tempdir_in(&self.folder)?;
        for file in &files {
            let to = new.path().join("files").join(file);
            fs::create_dir_all(to.parent().unwrap_or(new.path()))?;
            // Only the content: no rights or links come along.
            fs::write(&to, fs::read(folder.join(file))?)
                .with_context(|| format!("{} can't be copied", file.display()))?;
        }
        fs::write(
            new.path().join("design.json"),
            serde_json::to_vec_pretty(&design)?,
        )?;
        let to = self.folder.join(&design.id);
        let old = self.folder.join(format!(".old-{}", design.id));
        if to.exists() {
            let _ = fs::remove_dir_all(&old);
            fs::rename(&to, &old)?;
        }
        if let Err(error) = fs::rename(new.path(), &to) {
            let _ = fs::rename(&old, &to);
            return Err(error.into());
        }
        let _ = fs::remove_dir_all(&old);
        Ok(design)
    }

    /// Whether a design's page and the files it uses are those in `folder`.
    pub fn is_same(&self, design: &Design, folder: &Path, page: &Path) -> bool {
        let Ok(files) = used(folder, page, design.feed, &design.style) else {
            return false;
        };
        let own = self.folder.join(&design.id).join("files");
        slashes(page).is_ok_and(|page| page == design.page)
            && files.iter().all(|file| {
                let read = |folder: &Path| fs::read(folder.join(file)).ok();
                read(folder).is_some_and(|new| read(&own) == Some(new))
            })
    }

    /// Changes a design's name, looks or version.
    pub fn save(&self, design: &Design) -> Result<()> {
        ensure!(is_id(&design.id), "there's no design {:?}", design.id);
        let folder = self.folder.join(&design.id);
        fs::create_dir_all(&folder)?;
        let mut file = tempfile::NamedTempFile::new_in(&folder)?;
        file.write_all(&serde_json::to_vec_pretty(design)?)?;
        file.persist(folder.join("design.json"))?;
        Ok(())
    }

    /// Ours only go back to their first looks.
    pub fn remove(&self, id: &str) -> Result<()> {
        let design = self.get(id)?;
        match fs::remove_dir_all(self.folder.join(&design.id)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// Where its files are, for changing them. Ours have none.
    pub fn files(&self, design: &Design) -> Option<PathBuf> {
        (!design.is_own()).then(|| self.folder.join(&design.id).join("files"))
    }

    pub(crate) fn read(&self, design: &Design, path: &str) -> Option<(Vec<u8>, &'static str)> {
        let Some(files) = self.files(design) else {
            if let Some((_, font)) = FONTS.iter().find(|(name, _)| *name == path) {
                return Some((font.to_vec(), "font/ttf"));
            }
            let own = (OWN.iter()).find(|own| own.id == design.id && path.is_empty())?;
            return Some((own.html.into(), KINDS[0].1));
        };
        let path = Path::new(path);
        // Nothing but names, so it can't lead out of the folder.
        if !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            return None;
        }
        let kind = kind(path)?;
        let file = files.join(path).canonicalize().ok()?;
        if !file.starts_with(files.canonicalize().ok()?) {
            return None;
        }
        Some((fs::read(file).ok()?, kind))
    }

    fn free(&self, name: &str) -> String {
        let words: Vec<_> = (name
            .to_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
        let start: String = words.join("-").chars().take(30).collect();
        let start = match start.trim_end_matches('-') {
            "" => "design",
            start => start,
        };
        let is_free = |id: &String| {
            !OWN.iter().any(|own| own.id == *id) && !is_device(id) && !self.folder.join(id).exists()
        };
        (std::iter::once(start.to_owned()))
            .chain((2..).map(|number| format!("{start}-{number}")))
            .find(is_free)
            .expect("there's always another number")
    }
}

/// Windows has no folders with these names.
fn is_device(id: &str) -> bool {
    matches!(id, "con" | "prn" | "aux" | "nul")
        || (id.strip_prefix("com").or(id.strip_prefix("lpt")))
            .is_some_and(|port| port.len() == 1 && port.as_bytes()[0].is_ascii_digit())
}

/// It's also the name of a host.
pub(crate) fn is_id(id: &str) -> bool {
    (1..=40).contains(&id.len())
        && !id.starts_with('-')
        && !id.ends_with('-')
        && (id.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn slashes(path: &Path) -> Result<String> {
    let parts: Option<Vec<_>> = (path.components())
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    match parts {
        Some(parts) if !parts.is_empty() => Ok(parts.join("/")),
        _ => bail!("{} isn't a file of the design", path.display()),
    }
}

/// The page and every file whose name is in the page, in its looks or in
/// another file that's used. The folder may well be one with all downloads.
fn used(folder: &Path, page: &Path, feed: Feed, style: &Value) -> Result<BTreeSet<PathBuf>> {
    slashes(page)?;
    ensure!(
        kind(page).is_some_and(|kind| kind.starts_with("text/html")),
        "{} isn't an HTML page",
        page.display()
    );
    let page_text = fs::read(folder.join(page))
        .with_context(|| format!("{} can't be read", folder.join(page).display()))?;
    let mut left = Vec::new();
    let mut seen = 0;
    collect(folder, Path::new(""), 0, &mut seen, &mut left)?;
    left.retain(|file| file != page);

    let mut files = BTreeSet::from([page.to_owned()]);
    let mut texts = vec![normal(&page_text), normal(style.to_string().as_bytes())];
    let mut bytes = page_text.len() as u64;
    while let Some(text) = texts.pop() {
        let mut next = Vec::new();
        left.retain(|file| {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            // Its stylesheets can be switched in the settings.
            let is_choice = feed == Feed::HitCounterManager
                && file.parent() == page.parent()
                && kind(file).is_some_and(|kind| kind.starts_with("text/css"));
            let is_used = is_choice || text.contains(&name.to_lowercase());
            if is_used {
                next.push(file.clone());
            }
            !is_used
        });
        for file in next {
            let at = folder.join(&file);
            bytes += fs::metadata(&at)?.len();
            ensure!(
                files.len() < MOST_FILES && bytes <= MOST_BYTES,
                "{} uses too many or too large files",
                page.display()
            );
            if kind(&file).is_some_and(|kind| kind.starts_with("text/")) {
                texts.push(normal(&fs::read(&at)?));
            }
            files.insert(file);
        }
    }
    Ok(files)
}

fn normal(text: &[u8]) -> String {
    (String::from_utf8_lossy(text).to_lowercase()).replace("%20", " ")
}

fn collect(
    folder: &Path,
    inner: &Path,
    depth: usize,
    seen: &mut usize,
    files: &mut Vec<PathBuf>,
) -> Result<()> {
    for entry in fs::read_dir(folder.join(inner))?.flatten() {
        *seen += 1;
        ensure!(
            *seen <= MOST_SEEN,
            "{} has too many files",
            folder.display()
        );
        let (path, Ok(kind_of)) = (inner.join(entry.file_name()), entry.file_type()) else {
            continue;
        };
        // Links aren't followed.
        if kind_of.is_dir() && depth < DEEPEST {
            // One folder that can't be read is no reason to give up.
            let _ = collect(folder, &path, depth + 1, seen, files);
        } else if kind_of.is_file() && kind(&path).is_some() && path.to_str().is_some() {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write(folder: &Path, path: &str, text: &str) {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn a_page_brings_only_what_it_uses() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write(
            from.path(),
            "My Page.html",
            "<link href='css/a.css'><img src='my%20cat.png'>",
        );
        write(from.path(), "css/a.css", "src: url(../fonts/Souls.woff2)");
        write(from.path(), "fonts/souls.woff2", "font");
        write(from.path(), "my cat.png", "cat");
        write(from.path(), "passport.png", "private");
        write(from.path(), "save.xml", "private");
        let library = Library::new(to.path());
        let design = library
            .add(
                "My Page!",
                Feed::Own,
                from.path(),
                "My Page.html".as_ref(),
                json!({}),
            )
            .unwrap();
        assert_eq!((design.id.as_str(), design.version), ("my-page", 0));
        let has = |path| library.read(&design, path).is_some();
        assert!(has("My Page.html") && has("css/a.css") && has("fonts/souls.woff2"));
        assert!(has("my cat.png") && !has("passport.png") && !has("save.xml"));
        assert!(!has("../design.json") && !has("css/../../design.json") && !has("/etc/hosts"));

        let again = library
            .add(
                "My Page!",
                Feed::Own,
                from.path(),
                "My Page.html".as_ref(),
                json!({}),
            )
            .unwrap();
        assert_eq!((again.id.as_str(), again.version), ("my-page", 1));
        assert_eq!(library.list().len(), OWN.len() + 1);
        assert_eq!(
            (library.free("Aux"), library.free("com1")),
            ("aux-2".into(), "com1-2".into())
        );
        library.remove("my-page").unwrap();
        assert!(library.get("my-page").is_err());
    }

    #[test]
    fn ours_say_all_their_settings() {
        let folder = tempfile::tempdir().unwrap();
        for design in Library::new(folder.path()).list() {
            assert!(design.first_style().is_object(), "{}", design.id);
            assert_eq!(design.whole_style(), design.first_style());
        }
        // They're written down twice.
        for own in &OWN {
            let Colors {
                accent, back, hit, ..
            } = own.colors;
            for color in [accent, back, hit] {
                assert!(own.html.contains(color), "{}: {color}", own.id);
            }
        }
    }

    #[test]
    fn ours_keep_their_looks_and_go_back_to_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let library = Library::new(folder.path());
        let mut design = library.get(FIRST).unwrap();
        design.style = json!({ "accent": "#123456" });
        library.save(&design).unwrap();
        assert_eq!(library.get(FIRST).unwrap(), design);
        let style = design.whole_style();
        assert_eq!(
            (&style["accent"], &style["theme"]),
            (&json!("#123456"), &json!("pink"))
        );
        library.remove(FIRST).unwrap();
        assert_eq!(library.get(FIRST).unwrap().style, Value::Null);
        assert!(library.get("../x").is_err() && library.get("nothing").is_err());
    }
}
