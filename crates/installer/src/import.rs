//! What the installed app can take over from other tools. The app finds and
//! imports it with `veyveytool import`, so setup shows whatever that version
//! knows about.
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use veyveytool_update::output_within;

/// Something to import, in the app's own words.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Offer {
    pub id: String,
    pub title: String,
    pub detail: String,
}

/// A line the app prints while importing.
#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Progress { done: usize, total: usize },
    Imported { imported: String },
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

pub fn offers(executable: &Path, cancel: &AtomicBool) -> Result<Vec<Offer>> {
    const LONGEST: Duration = Duration::from_secs(60);
    let output = output_within(app(executable), LONGEST, cancel)
        .context("Can't ask veyveytool what to import")?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    serde_json::from_slice(&output.stdout).context("Can't read what veyveytool found")
}

/// Imports the offers with these ids and returns what the app says about it.
/// `progress` gets how many files are done, and of how many.
pub fn import(
    executable: &Path,
    ids: &[String],
    progress: &mut dyn FnMut(usize, usize),
) -> Result<String> {
    let mut child = (app(executable).arg("--").args(ids).spawn())
        .context("Can't start veyveytool to import")?;
    let mut errors = child.stderr.take().context("No error output")?;
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        errors.read_to_end(&mut text).map(|_| text)
    });
    let lines = BufReader::new(child.stdout.take().context("No output")?).lines();
    let mut said = String::new();
    for line in lines {
        match serde_json::from_str(&line?).context("Can't read how the import goes")? {
            Line::Progress { done, total } => progress(done, total),
            Line::Imported { imported } => said = imported,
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
    use super::{Offer, import, offers};
    use std::path::PathBuf;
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
            r#"[ "$*" = "import --json" ] && echo '[{"id":"a","title":"DS3","detail":"2 saves","new":1}]'"#,
        );
        let offer = Offer {
            id: "a".into(),
            title: "DS3".into(),
            detail: "2 saves".into(),
        };
        assert_eq!(offers(&app, &AtomicBool::new(false)).unwrap(), [offer]);
    }

    #[test]
    fn a_version_that_cannot_import_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, "echo 'unknown command' >&2; exit 2");
        let error = offers(&app, &AtomicBool::new(false))
            .unwrap_err()
            .to_string();
        assert_eq!(error, "unknown command");
    }

    #[test]
    fn looking_for_offers_can_be_cancelled() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, "exec sleep 5");
        let started = std::time::Instant::now();
        assert!(offers(&app, &AtomicBool::new(true)).is_err());
        assert!(started.elapsed().as_secs() < 3);
    }

    #[test]
    fn progress_and_the_result_come_through() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(
            &folder,
            r#"[ "$3" = "--" ] && [ "$4" = "a b" ] || exit 1
            echo '{"done":1,"total":2}'; echo '{"done":2,"total":2}'
            echo '{"imported":"Imported 2 saves"}'"#,
        );
        let mut steps = Vec::new();
        let said = import(&app, &["a b".into()], &mut |done, total| {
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
        let error = import(&app, &["a".into()], &mut |_, _| {}).unwrap_err();
        assert_eq!(error.to_string(), "Error: disk full");
    }
}
