use super::{
    Api, Downloaded, GitHub, Release, Sink, asset_name, changes, checksum, listed_checksum, newer,
    parse_version, repository, update_from,
};
use crate::{Provenance, Status, Step};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};

#[test]
fn versions_compare_by_number() {
    assert_eq!(parse_version("v0.5.10"), Some((0, 5, 10)));
    assert!(parse_version("0.5.10") > parse_version("0.5.9"));
    for text in ["", "v0.5", "0.5.1.2", "0.5.1-rc1", "latest"] {
        assert_eq!(parse_version(text), None, "{text}");
    }
}

#[test]
fn the_repository_is_found_in_every_kind_of_remote() {
    for remote in [
        "git@github.com:owner/tool.git",
        "ssh://git@github.com/owner/tool.git",
        "https://github.com/owner/tool",
        "https://user:secret@github.com/owner/tool.git/",
    ] {
        assert_eq!(repository(remote), Some("owner/tool"), "{remote}");
    }
    for remote in [
        "",
        "/home/user/tool",
        "https://gitlab.com/owner/tool",
        "https://github.com/owner",
        "https://github.com/owner/tool/../other",
        "https://github.com/owner/tool?x=1",
    ] {
        assert_eq!(repository(remote), None, "{remote}");
    }
}

#[test]
fn checksums_are_read_in_text_and_binary_format() {
    let sums = "aa11  tool-1\nbb22 *tool-2\n";
    assert_eq!(listed_checksum(sums, "tool-1"), Some("aa11"));
    assert_eq!(listed_checksum(sums, "tool-2"), Some("bb22"));
    assert_eq!(listed_checksum(sums, "tool"), None);
}

fn release(version: &str, base: &str, binary: bool) -> Value {
    let mut assets = vec![json!({"name": "SHA256SUMS", "url": format!("{base}/sums/{version}")})];
    assets.push(json!({"name": asset_name("unpack"), "url": format!("{base}/unpack"), "size": 1}));
    if binary {
        let name = asset_name(version).unwrap();
        assets.push(json!({
            "name": name,
            "url": format!("{base}/binary/{version}"),
            "size": b"new binary\n".len(),
        }));
    }
    json!({
        "tag_name": format!("v{version}"),
        "published_at": "2026-12-24T10:00:00Z",
        "body": format!("### Fixed\n- Something in {version}\n"),
        "draft": false,
        "prerelease": false,
        "assets": assets,
    })
}

fn read(releases: &[Value]) -> Vec<Release> {
    let read = |release: &Value| {
        let json = veyveytool_json::parse(release.to_string().as_bytes()).unwrap();
        Release::read(&json)
    };
    releases.iter().filter_map(read).collect()
}

#[test]
fn the_newest_release_with_a_binary_is_offered_with_all_notes_since() {
    let mut draft = release("0.9.0", "x", true);
    draft["draft"] = true.into();
    let mut preview = release("0.8.0", "x", true);
    preview["prerelease"] = true.into();
    let releases = [
        release("0.5.1", "x", true),
        release("0.5.10", "x", true),
        release("0.5.2", "x", false),
        // Its binaries are still being built.
        release("0.6.0", "x", false),
        draft,
        preview,
    ];
    let Status::Available {
        commit,
        version,
        changelog,
        ..
    } = newer(read(&releases), (0, 5, 1))
    else {
        panic!("0.5.10 is newer");
    };
    assert_eq!(
        (commit.as_str(), version.as_deref()),
        ("v0.5.10", Some("0.5.10"))
    );
    let changelog = changelog.unwrap();
    let headings: Vec<_> = changelog.lines().filter(|l| l.starts_with("## ")).collect();
    assert_eq!(
        headings,
        ["## 0.5.10 — 2026-12-24", "## 0.5.2 — 2026-12-24"]
    );

    assert_eq!(newer(read(&releases), (0, 5, 10)), Status::UpToDate);
    assert_eq!(newer(Vec::new(), (0, 0, 0)), Status::UpToDate);
}

type Log = Arc<Mutex<Vec<(String, bool)>>>;

/// A GitHub that only answers with the right token unless it is `public`, and
/// sends downloads elsewhere. With a file `/limited`, that is its answer to
/// everyone without the token. Logs each path and whether the token came along.
fn github(public: bool, files: impl FnOnce(&str) -> HashMap<String, Vec<u8>>) -> (String, Log) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let files = files(&base);
    let log = Log::default();
    let (seen, address) = (log.clone(), base.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let first = lines.next().unwrap().unwrap();
            let path = first.split(' ').nth(1).unwrap().to_owned();
            let signed_in = lines
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .any(|line| line == "Authorization: Bearer secret");
            seen.lock().unwrap().push((path.clone(), signed_in));
            let (status, extra, body) = if let Some(stored) = path.strip_prefix("/stored") {
                ("200 OK", String::new(), files[stored].clone())
            } else if let (false, Some(answer)) = (signed_in, files.get("/limited")) {
                ("403 rate limit exceeded", String::new(), answer.clone())
            } else if !signed_in && !public {
                ("404 Not Found", String::new(), Vec::new())
            } else if path.starts_with("/repos/") {
                let page = path.rsplit('&').next().unwrap();
                let list = files.get(page).unwrap_or_else(|| &files["/releases"]);
                ("200 OK", String::new(), list.clone())
            } else {
                let to = format!("Location: {address}/stored{path}\r\n");
                ("302 Found", to, Vec::new())
            };
            let length = body.len();
            write!(
                stream,
                "HTTP/1.1 {status}\r\n{extra}Content-Length: {length}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        }
    });
    (base, log)
}

fn installed_build() -> Provenance {
    Provenance {
        version: "0.5.1".into(),
        remote: "git@github.com:owner/tool.git".into(),
        ..Provenance::default()
    }
}

fn github_with(sum: &str) -> (String, Log) {
    github(false, one_release(sum))
}

fn public_github(sum: &str) -> (String, Log) {
    github(true, one_release(sum))
}

fn one_release(sum: &str) -> impl FnOnce(&str) -> HashMap<String, Vec<u8>> {
    let sums = format!("{sum}  {}\n", asset_name("0.5.2").unwrap());
    |base| {
        let list = Value::from(vec![release("0.5.2", base, true)]);
        HashMap::from([
            ("/releases".into(), list.to_string().into_bytes()),
            ("/sums/0.5.2".into(), sums.into_bytes()),
            ("/binary/0.5.2".into(), b"new binary\n".to_vec()),
        ])
    }
}

/// Of some other file.
const OTHER_SUM: &str = "3f0ae8ebc7cc4d6c4fcdd6bf5a9cdcd3e9d3e6d9e8b0cd4a4d0e9b3b3a5f5d56";

fn sum_of_new_binary(folder: &std::path::Path) -> String {
    let file = folder.join("sum");
    std::fs::write(&file, b"new binary\n").unwrap();
    checksum(&file).unwrap()
}

#[test]
fn a_private_release_is_downloaded_checked_and_installed() {
    let folder = tempfile::tempdir().unwrap();
    let executable = folder.path().join("tool");
    std::fs::write(&executable, "old binary").unwrap();
    let (base, log) = github_with(&sum_of_new_binary(folder.path()));
    let mut api = Api {
        base: &base,
        repository: "owner/tool",
        token: None,
        find_token: || Some("secret".into()),
    };
    let mut steps = Vec::new();
    let mut progress = |step: Step| steps.push(format!("{step:?}"));
    let build = installed_build();
    update_from(&mut api, &build, "v0.5.2", &executable, &mut progress).unwrap();
    assert_eq!(steps, ["Fetching", "Installing"]);
    assert_eq!(std::fs::read(&executable).unwrap(), b"new binary\n");
    let backup = executable.with_extension("old");
    assert_eq!(std::fs::read(backup).unwrap(), b"old binary");

    // Asked anonymously first, and the token stays with the API.
    let log = log.lock().unwrap();
    assert!(!log[0].1);
    assert!(
        log[1..]
            .iter()
            .all(|(path, token)| *token != path.starts_with("/stored"))
    );
    assert_eq!(
        log.iter()
            .filter(|(path, _)| path.starts_with("/stored"))
            .count(),
        2
    );
}

#[test]
fn a_damaged_download_leaves_the_installed_binary_alone() {
    let folder = tempfile::tempdir().unwrap();
    let executable = folder.path().join("tool");
    std::fs::write(&executable, "old binary").unwrap();
    let (base, _) = github_with(OTHER_SUM);
    let mut api = Api {
        base: &base,
        repository: "owner/tool",
        token: Some("secret".into()),
        find_token: || None,
    };
    let build = installed_build();
    let error = update_from(&mut api, &build, "v0.5.2", &executable, &mut |_| {}).unwrap_err();
    assert!(error.to_string().contains("checksum differs"), "{error:#}");
    assert_eq!(std::fs::read(&executable).unwrap(), b"old binary");
    let left: Vec<_> = std::fs::read_dir(folder.path())
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
}

#[test]
fn without_an_account_the_error_says_how_to_sign_in() {
    let (base, _) = github_with("");
    let mut api = Api {
        base: &base,
        repository: "owner/tool",
        token: None,
        find_token: || None,
    };
    let error = api.releases(None).err().unwrap().to_string();
    assert!(error.contains("gh auth login"), "{error}");
}

#[test]
fn too_many_requests_are_not_taken_for_a_private_repository() {
    let (base, _) = github(true, |base| {
        let answer = br#"{"message":"API rate limit exceeded for 192.0.2.1."}"#;
        let mut files = one_release("")(base);
        files.insert("/limited".into(), answer.to_vec());
        files
    });
    let mut api = Api {
        base: &base,
        repository: "owner/tool",
        token: None,
        find_token: || None,
    };
    let error = api.releases(None).err().unwrap().to_string();
    assert!(error.contains("Try again in an hour"), "{error}");

    // The answer to a download is in the file.
    let folder = tempfile::tempdir().unwrap();
    let sink = Sink {
        file: &folder.path().join("download"),
        watch: &mut |_| ControlFlow::Continue(()),
    };
    let url = format!("{base}/binary/0.5.2");
    let error = api.get(&url, "*/*", Some(sink)).unwrap_err().to_string();
    assert!(error.contains("Try again in an hour"), "{error}");

    // An account has a limit of its own.
    api.find_token = || Some("secret".into());
    assert_eq!(api.releases(None).unwrap().len(), 1);
}

fn ignore(_: Downloaded) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

#[test]
fn the_newest_release_is_downloaded_for_a_first_install() {
    let folder = tempfile::tempdir().unwrap();
    let sum = sum_of_new_binary(folder.path());
    let (base, _) = public_github(&sum);
    let github = GitHub::new("owner/tool").with_api(base);
    let file = folder.path().join("download");
    let version = github.download_newest(&file, &mut ignore).unwrap();
    assert_eq!(version, "0.5.2");
    assert_eq!(std::fs::read(&file).unwrap(), b"new binary\n");
}

#[test]
fn a_cancelled_download_stops_at_once() {
    let folder = tempfile::tempdir().unwrap();
    let (base, _) = public_github(OTHER_SUM);
    let github = GitHub::new("owner/tool").with_api(base);
    let mut seen = None;
    let error = github
        .download_newest(&folder.path().join("download"), &mut |at| {
            seen = Some((at.version.to_owned(), at.total));
            ControlFlow::Break(())
        })
        .unwrap_err();
    assert!(error.to_string().contains("cancelled"), "{error:#}");
    assert_eq!(seen, Some(("0.5.2".into(), 11)));
}

#[test]
fn a_stand_in_for_github_never_gets_a_token() {
    let (base, log) = github_with(OTHER_SUM);
    let github = GitHub::new("owner/tool").with_api(base);
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("download");
    let error = github.download_newest(&file, &mut ignore).unwrap_err();
    assert!(error.to_string().contains("isn't signed in"), "{error:#}");
    assert!(log.lock().unwrap().iter().all(|(_, token)| !token));
}

#[test]
fn the_table_of_downloads_is_no_change() {
    let body = include_str!("../../../../packaging/downloads.md").to_owned() + "\n### Fixed\n- A\n";
    assert_eq!(changes(&body), "### Fixed\n- A");
    assert_eq!(changes("### Fixed\n- A\n"), "### Fixed\n- A");
}

#[test]
fn the_token_only_goes_to_the_api() {
    let mut api = Api {
        base: "https://api.example",
        repository: "owner/tool",
        token: Some("secret".into()),
        find_token: || None,
    };
    for url in [
        "https://api.example.evil/x",
        "https://api.example@evil/x",
        "http://api.example/x",
    ] {
        let error = api.get(url, "x", None).unwrap_err().to_string();
        assert!(error.contains("Unexpected address"), "{url}: {error}");
    }
}

#[test]
fn an_old_version_gets_every_release_since() {
    let (base, log) = github(true, |base| {
        let page = |versions: std::ops::RangeInclusive<u32>| {
            let list = versions
                .rev()
                .map(|n| release(&format!("0.5.{n}"), base, true));
            Value::from(list.collect::<Vec<_>>())
                .to_string()
                .into_bytes()
        };
        HashMap::from([
            ("page=1".into(), page(151..=250)),
            ("page=2".into(), page(51..=150)),
            ("page=3".into(), page(1..=50)),
        ])
    });
    let mut api = Api {
        base: &base,
        repository: "owner/tool",
        token: None,
        find_token: || None,
    };
    assert_eq!(api.releases(Some((0, 5, 60))).unwrap().len(), 200);
    assert_eq!(log.lock().unwrap().len(), 2);
    assert_eq!(api.releases(Some((0, 4, 0))).unwrap().len(), 250);
    assert_eq!(api.releases(None).unwrap().len(), 100);
}

#[test]
fn a_redirect_does_not_leave_encryption() {
    let github = "https://api.github.com/x";
    assert!(super::stays_encrypted(github, "https://objects.example/x").is_ok());
    assert!(super::stays_encrypted("http://127.0.0.1:1/x", "http://127.0.0.1:2/x").is_ok());
    for plain in [
        "http://objects.example/x",
        "ftp://x",
        "file:///etc/passwd",
        "",
    ] {
        assert!(super::stays_encrypted(github, plain).is_err(), "{plain}");
    }
}
