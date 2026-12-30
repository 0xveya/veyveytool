//! What the installed app can take over from other tools. The app finds and
//! imports it with `veyveytool import`, so setup shows whatever that version
//! knows about.
use anyhow::{Context, Result, bail};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use veyveytool_json::{Value, parse};
use veyveytool_update::output_within;

/// Something to import, in the app's own words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub id: String,
    pub title: String,
    pub detail: String,
    /// What would be added, a line for each.
    pub brings: Vec<String>,
    /// What is set already and only changes if it may be replaced.
    pub replaces: Vec<String>,
    /// What stays behind.
    pub left: Vec<String>,
    /// Whether it's one of several games that the saves could be from.
    pub is_guess: bool,
}

impl Offer {
    fn read(json: &Value) -> Result<Self> {
        let list = |key| match json.get(key) {
            Value::Null => Ok(Vec::new()),
            list => texts(list).with_context(|| format!("field `{key}` isn't a list of strings")),
        };
        Ok(Self {
            id: text(json, "id")?,
            title: text(json, "title")?,
            detail: text(json, "detail")?,
            brings: list("brings")?,
            replaces: list("replaces")?,
            left: list("left")?,
            is_guess: json.get("is_guess").is_true(),
        })
    }
}

fn text(json: &Value, key: &str) -> Result<String> {
    let text = json.get(key).as_str().map(str::to_owned);
    text.with_context(|| format!("missing field `{key}`"))
}

fn texts(json: &Value) -> Option<Vec<String>> {
    let texts = json.as_list()?.iter();
    texts.map(|text| Some(text.as_str()?.to_owned())).collect()
}

/// What was chosen to import.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    pub ids: Vec<String>,
    /// Those of them that may replace what is set already.
    pub replace: Vec<String>,
    /// The files and folders that some of them were found in, if someone had
    /// to choose them.
    pub from: Vec<PathBuf>,
}

fn app(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    command
        .args(["import", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// What is on this computer, or in a file or folder.
pub fn offers(executable: &Path, from: Option<&Path>, cancel: &AtomicBool) -> Result<Vec<Offer>> {
    const LONGEST: Duration = Duration::from_secs(60);
    let mut command = app(executable);
    if let Some(from) = from {
        command.arg("--from").arg(from);
    }
    let output =
        output_within(command, LONGEST, cancel).context("Can't ask veyveytool what to import")?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    read_offers(&output.stdout).context("Can't read what veyveytool found")
}

fn read_offers(json: &[u8]) -> Result<Vec<Offer>> {
    let json = parse(json)?;
    let offers = json.as_list().context("expected a list")?;
    offers.iter().map(Offer::read).collect()
}

/// Imports what was chosen and returns what the app says about it.
/// `progress` gets how many files are done, and of how many.
pub fn import(
    executable: &Path,
    chosen: &Chosen,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<String> {
    let mut command = app(executable);
    for from in &chosen.from {
        command.arg("--from").arg(from);
    }
    for id in &chosen.replace {
        // In one piece, as an id could start like an option.
        command.arg(format!("--replace={id}"));
    }
    let mut child = (command.arg("--").args(&chosen.ids).spawn())
        .context("Can't start veyveytool to import")?;
    let mut errors = child.stderr.take().context("No error output")?;
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        errors.read_to_end(&mut text).map(|_| text)
    });
    let lines = BufReader::new(child.stdout.take().context("No output")?).lines();
    let mut said = String::new();
    for line in lines {
        let line = parse(line?.as_bytes()).context("Can't read how the import goes")?;
        let count = |key| usize::try_from(line.get(key).as_count()?).ok();
        if let (Some(done), Some(total)) = (count("done"), count("total")) {
            progress(done, total);
        } else if let Some(imported) = line.get("imported").as_str() {
            imported.clone_into(&mut said);
        } else {
            bail!("Can't read how the import goes: neither progress nor a result");
        }
    }
    let status = child.wait()?;
    if !status.success() {
        let text = errors.join().ok().and_then(Result::ok).unwrap_or_default();
        bail!("{}", String::from_utf8_lossy(&text).trim());
    }
    Ok(said)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::{Chosen, Offer, import, offers};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicBool;

    /// A stand-in for the app that runs `script`. Another process writes it:
    /// while this one has it open for writing, a test that starts something
    /// at that moment would pass it on, and it couldn't run yet.
    fn app(folder: &tempfile::TempDir, script: &str) -> PathBuf {
        let path = folder.path().join("veyveytool");
        let write = r#"printf '#!/bin/sh\n%s\n' "$1" > "$0" && chmod +x "$0""#;
        let mut shell = std::process::Command::new("/bin/sh");
        let written = shell.args(["-c", write]).arg(&path).arg(script).status();
        assert!(written.unwrap().success());
        path
    }

    #[test]
    fn the_app_says_what_it_found() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(
            &folder,
            r#"[ "$*" = "import --json" ] && echo '[{"id":"a","title":"DS3","detail":"2 saves","left":["x"],"new":1}]'"#,
        );
        let offer = Offer {
            id: "a".into(),
            title: "DS3".into(),
            detail: "2 saves".into(),
            left: vec!["x".into()],
            ..Offer::default()
        };
        assert_eq!(
            offers(&app, None, &AtomicBool::new(false)).unwrap(),
            [offer]
        );
    }

    #[test]
    fn a_version_that_cannot_import_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, "echo 'unknown command' >&2; exit 2");
        let error = offers(&app, None, &AtomicBool::new(false))
            .unwrap_err()
            .to_string();
        assert_eq!(error, "unknown command");
    }

    #[test]
    fn looking_for_offers_can_be_cancelled() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, "exec sleep 5");
        let started = std::time::Instant::now();
        assert!(offers(&app, Some(Path::new("/")), &AtomicBool::new(true)).is_err());
        assert!(started.elapsed().as_secs() < 3);
    }

    #[test]
    fn progress_and_the_result_come_through() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(
            &folder,
            r#"[ "$*" = "import --json --from /x y --replace=-a -- a b -a" ] && [ "$7" = "a b" ] || exit 1
            echo '{"done":1,"total":2}'; echo '{"done":2,"total":2}'
            echo '{"imported":"Imported 2 saves"}'"#,
        );
        let mut steps = Vec::new();
        let chosen = Chosen {
            ids: vec!["a b".into(), "-a".into()],
            replace: vec!["-a".into()],
            from: vec!["/x y".into()],
        };
        let said = import(&app, &chosen, &mut |done, total| {
            steps.push((done, total));
        });
        assert_eq!(said.unwrap(), "Imported 2 saves");
        assert_eq!(steps, [(1, 2), (2, 2)]);
    }

    #[test]
    fn a_failed_import_says_why() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(
            &folder,
            r#"echo '{"done":0,"total":2}'; echo 'Error: disk full' >&2; exit 1"#,
        );
        let error = import(&app, &Chosen::default(), &mut |_, _| {}).unwrap_err();
        assert_eq!(error.to_string(), "Error: disk full");
    }
}
