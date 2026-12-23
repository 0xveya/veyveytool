//! Updates from the repository's GitHub releases: the binary for this platform,
//! checked against the release's `SHA256SUMS`.
//!
//! Private repositories work with a token the user already has: `GH_TOKEN`,
//! the GitHub CLI's login or git's stored credential for github.com. It is only
//! sent to the API, on curl's standard input and never as an argument.
use crate::build::install;
use crate::fs::{probe_dir_writable, quiet_command};
use crate::git::non_interactive;
use crate::{Provenance, Status, Step};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

const API: &str = "https://api.github.com";
const CHECKSUMS: &str = "SHA256SUMS";

/// `major.minor.patch`.
type Version = (u32, u32, u32);

fn parse_version(text: &str) -> Option<Version> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut next = || parts.next()?.parse().ok();
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// What the release calls the binary for this platform.
fn asset_name(version: &str) -> Option<String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some(format!("veyveytool-{version}-linux-x86_64")),
        ("windows", "x86_64") => Some(format!("veyveytool-{version}-windows-x86_64.exe")),
        _ => None,
    }
}

/// `owner/name` of a GitHub remote, in any of the forms git accepts.
fn repository(remote: &str) -> Option<&str> {
    let (_, path) = remote.split_once("github.com")?;
    let path = path.strip_prefix([':', '/'])?.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    let plain = |s: &str| {
        !s.is_empty()
            && (s.chars()).all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (plain(owner) && plain(name)).then_some(path)
}

/// Why this build can't be updated from releases, if it can't.
pub(crate) fn unsupported(provenance: &Provenance) -> Option<&'static str> {
    if repository(&provenance.remote).is_none() {
        Some("This build doesn't come from a GitHub repository, so it has no releases")
    } else if asset_name("").is_none() {
        Some("Releases only have binaries for 64-bit Linux and Windows on x86")
    } else {
        None
    }
}

struct Release {
    tag: String,
    version: Version,
    /// `YYYY-MM-DD`.
    date: String,
    notes: String,
    /// API addresses of the binary for this platform and of the checksums.
    downloads: Option<(String, String)>,
}

impl Release {
    fn name(&self) -> String {
        let (major, minor, patch) = self.version;
        format!("{major}.{minor}.{patch}")
    }

    /// `None` for drafts, previews and tags that aren't versions.
    fn read(json: &Value) -> Option<Self> {
        let text = |key: &str| json[key].as_str().unwrap_or_default();
        if json["draft"] == true || json["prerelease"] == true {
            return None;
        }
        let version = parse_version(text("tag_name"))?;
        let mut release = Self {
            tag: text("tag_name").to_owned(),
            version,
            date: text("published_at").chars().take(10).collect(),
            notes: text("body").trim().to_owned(),
            downloads: None,
        };
        let address = |name: &str| {
            let assets = json["assets"].as_array()?;
            let asset = assets.iter().find(|asset| asset["name"] == name)?;
            asset["url"].as_str().map(str::to_owned)
        };
        release.downloads = asset_name(&release.name())
            .and_then(|n| address(&n))
            .zip(address(CHECKSUMS));
        Some(release)
    }
}

/// The newest release with a binary for this platform, and the notes of all
/// releases after `installed`.
fn newer(mut releases: Vec<Release>, installed: Version) -> Status {
    releases.retain(|release| release.version > installed);
    releases.sort_by_key(|release| std::cmp::Reverse(release.version));
    let Some(newest) = releases.iter().position(|r| r.downloads.is_some()) else {
        return Status::UpToDate;
    };
    let releases = &releases[newest..];
    let sections = releases.iter().filter(|r| !r.notes.is_empty());
    let changelog = sections
        .map(|r| format!("## {} — {}\n\n{}", r.name(), r.date, r.notes))
        .collect::<Vec<_>>()
        .join("\n\n");
    Status::Available {
        commit: releases[0].tag.clone(),
        changes: Vec::new(),
        version: Some(releases[0].name()),
        changelog: (!changelog.is_empty()).then_some(changelog),
    }
}

/// The checksum `sums` lists for `name`, in `sha256sum`'s format.
fn listed_checksum<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (sum, file) = line.split_once(char::is_whitespace)?;
        (file.trim_start().trim_start_matches('*') == name).then_some(sum)
    })
}

fn checksum(path: &Path) -> Result<String> {
    let mut hasher = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut hasher)?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// A token the user already has for github.com.
fn find_token() -> Option<String> {
    let usable = |token: String| {
        let token = token.trim().to_owned();
        (!token.is_empty()
            && token
                .chars()
                .all(|c| c.is_ascii_graphic() && c != '"' && c != '\\'))
        .then_some(token)
    };
    for name in ["GH_TOKEN", "GITHUB_TOKEN"] {
        if let Some(token) = std::env::var(name).ok().and_then(usable) {
            return Some(token);
        }
    }
    let cli = quiet_command("gh")
        .args(["auth", "token", "--hostname", "github.com"])
        .stdin(Stdio::null())
        .output();
    if let Ok(out) = cli
        && out.status.success()
        && let Some(token) = String::from_utf8(out.stdout).ok().and_then(usable)
    {
        return Some(token);
    }
    let mut command = quiet_command("git");
    command.args(["credential", "fill"]);
    non_interactive(&mut command);
    // Credential managers may open a window of their own; a check in the
    // background must not.
    command.env("GCM_INTERACTIVE", "never");
    let out = with_input(command, b"protocol=https\nhost=github.com\n\n").ok()?;
    let answer = String::from_utf8(out.stdout).ok()?;
    let password = answer.lines().find_map(|l| l.strip_prefix("password="))?;
    usable(password.to_owned())
}

fn with_input(
    mut command: std::process::Command,
    input: &[u8],
) -> std::io::Result<std::process::Output> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input)?;
    }
    child.wait_with_output()
}

struct Response {
    status: u16,
    redirect: String,
    /// Empty when it was written to a file.
    body: Vec<u8>,
}

/// One request without following redirects, so that a token never leaves the
/// server it is for.
fn request(url: &str, accept: &str, token: Option<&str>, file: Option<&Path>) -> Result<Response> {
    let mut command = quiet_command("curl");
    command
        .args(["-sS", "--connect-timeout", "15", "--config", "-"])
        .args(["--write-out", "\n%{http_code} %{redirect_url}", "--output"])
        .arg(file.unwrap_or(Path::new("-")));
    if file.is_none() {
        command.args(["--max-time", "30"]);
    }
    command.args(["--", url]);
    let mut config = format!("header = \"Accept: {accept}\"\n");
    if let Some(token) = token {
        config.push_str(&format!("header = \"Authorization: Bearer {token}\"\n"));
    }
    let out = match with_input(command, config.as_bytes()) {
        Ok(out) => out,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!("curl isn't installed (or not on PATH), and downloads need it")
        }
        Err(error) => return Err(error).context("Run curl"),
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("Can't reach GitHub: {}", stderr.trim());
    }
    let mut body = out.stdout;
    let line = body
        .iter()
        .rposition(|b| *b == b'\n')
        .context("curl gave no status")?;
    let outcome = String::from_utf8_lossy(&body[line + 1..]).into_owned();
    body.truncate(line);
    let (status, redirect) = outcome.split_once(' ').unwrap_or((&outcome, ""));
    Ok(Response {
        status: status.parse().context("curl gave no status")?,
        redirect: redirect.trim().to_owned(),
        body,
    })
}

/// GitHub's API for one repository.
struct Api<'a> {
    base: &'a str,
    repository: &'a str,
    token: Option<String>,
    find_token: fn() -> Option<String>,
}

impl<'a> Api<'a> {
    fn new(provenance: &'a Provenance) -> Result<Self> {
        Ok(Self {
            base: API,
            repository: repository(&provenance.remote).context("Not a GitHub repository")?,
            token: None,
            find_token,
        })
    }

    /// Asks without a token first: public repositories need none.
    fn get(&mut self, url: &str, accept: &str, file: Option<&Path>) -> Result<Vec<u8>> {
        ensure!(url.starts_with(self.base), "Unexpected address {url}");
        let mut response = request(url, accept, self.token.as_deref(), file)?;
        if matches!(response.status, 401 | 403 | 404) && self.token.is_none() {
            self.token = (self.find_token)();
            if self.token.is_some() {
                response = request(url, accept, self.token.as_deref(), file)?;
            }
        }
        if matches!(response.status, 301 | 302 | 307 | 308) {
            response = request(&response.redirect, accept, None, file)?;
        }
        match response.status {
            200 => Ok(response.body),
            401 | 403 | 404 => bail!(
                "GitHub shows no releases of {} to {}. The repository is private: sign in with \
                 `gh auth login`, or let git store a token for github.com, with an account that \
                 can read it",
                self.repository,
                if self.token.is_some() {
                    "your account"
                } else {
                    "someone who isn't signed in"
                },
            ),
            status => bail!("GitHub answered with status {status}"),
        }
    }

    fn releases(&mut self) -> Result<Vec<Release>> {
        let url = format!(
            "{}/repos/{}/releases?per_page=30",
            self.base, self.repository
        );
        let body = self.get(&url, "application/vnd.github+json", None)?;
        let json: Value = serde_json::from_slice(&body).context("Read the list of releases")?;
        let list = json.as_array().context("Read the list of releases")?;
        Ok(list.iter().filter_map(Release::read).collect())
    }

    /// Downloads the binary of `tag` to `file` and checks it.
    fn download(&mut self, tag: &str, file: &Path) -> Result<Version> {
        let releases = self.releases()?;
        let release = (releases.into_iter())
            .find(|release| release.tag == tag)
            .with_context(|| format!("There is no release {tag}"))?;
        let (binary, sums) = release
            .downloads
            .as_ref()
            .with_context(|| format!("Release {tag} has no binary for this platform"))?;
        let raw = "application/octet-stream";
        let sums = self.get(sums, raw, None)?;
        let name = asset_name(&release.name()).unwrap_or_default();
        let sums = String::from_utf8_lossy(&sums);
        let expected = listed_checksum(&sums, &name)
            .with_context(|| format!("Release {tag} lists no checksum for {name}"))?;
        self.get(binary, raw, Some(file))?;
        ensure!(
            checksum(file)?.eq_ignore_ascii_case(expected),
            "The download of {name} is damaged: its checksum differs from the release's. \
             The installed version is unchanged; try again"
        );
        Ok(release.version)
    }
}

fn installed(provenance: &Provenance) -> Result<Version> {
    parse_version(&provenance.version)
        .with_context(|| format!("Not a version: {}", provenance.version))
}

pub(crate) fn check(provenance: &Provenance) -> Result<Status> {
    let releases = Api::new(provenance)?.releases()?;
    Ok(newer(releases, installed(provenance)?))
}

/// Removes the download however the update ends.
struct Download(PathBuf);

impl Drop for Download {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn update(
    provenance: &Provenance,
    tag: &str,
    executable: &Path,
    progress: &mut dyn FnMut(Step),
) -> Result<()> {
    update_from(
        &mut Api::new(provenance)?,
        provenance,
        tag,
        executable,
        progress,
    )
}

fn update_from(
    api: &mut Api,
    provenance: &Provenance,
    tag: &str,
    executable: &Path,
    progress: &mut dyn FnMut(Step),
) -> Result<()> {
    let folder = executable
        .parent()
        .context("Can't find the folder veyveytool is in")?;
    let system = executable.starts_with("/usr") && !executable.starts_with("/usr/local");
    if system || executable.starts_with("/nix") {
        bail!("Your package manager installed this veyveytool, so update it there");
    }
    probe_dir_writable(folder).with_context(|| {
        format!(
            "Can't replace {} because its folder isn't writable. Move veyveytool to a folder \
             you own (not Program Files), then update again",
            executable.display()
        )
    })?;
    progress(Step::Fetching);
    let download = Download(folder.join(format!(".vt-download-{}.tmp", std::process::id())));
    let version = api.download(tag, &download.0)?;
    ensure!(
        version > installed(provenance)?,
        "{tag} isn't newer than this build"
    );
    progress(Step::Installing);
    install(&download.0, executable)
}

/// Whether the releases can be read, for the self test.
pub(crate) fn probe(provenance: &Provenance) -> Result<String> {
    let mut api = Api::new(provenance)?;
    let releases = api.releases()?;
    let newest = releases.iter().max_by_key(|release| release.version);
    Ok(match newest {
        Some(release) => format!("{} (newest: {})", api.repository, release.name()),
        None => format!("{} (no releases yet)", api.repository),
    })
}

#[cfg(test)]
mod tests;
