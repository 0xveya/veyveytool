//! Updates from the repository's GitHub releases: the binary for this platform,
//! checked against the release's `SHA256SUMS`.
//!
//! Private repositories work with a token the user already has: `GH_TOKEN`,
//! the GitHub CLI's login or git's stored credential for github.com. It is only
//! sent to the API, on curl's standard input and never as an argument.
use crate::build::install;
use crate::fs::{
    GIVE_UP_WHEN_QUIET, curl_basics, download_file, probe_dir_writable, quiet_command,
};
use crate::git::non_interactive;
use crate::lock::{InstallLock, lock_folder};
use crate::{Provenance, Status, Step};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::ops::ControlFlow;
use std::path::Path;
use std::process::{Child, Output, Stdio};
use std::time::Duration;
use veyveytool_json::Value;

const API: &str = "https://api.github.com";
const CHECKSUMS: &str = "SHA256SUMS";
/// curl's exit code when it can't write what it received.
const CURL_WRITE_ERROR: i32 = 23;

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

/// Where the files of a release are.
struct Assets {
    /// API address of the binary for this platform.
    binary: String,
    /// The binary's size in bytes.
    size: u64,
    /// API address of the checksums.
    sums: String,
}

impl Assets {
    fn read(json: &Value, version: &str) -> Option<Self> {
        let assets = json.as_list()?;
        let find = |name: &str| {
            assets
                .iter()
                .find(|asset| asset.get("name").as_str() == Some(name))
        };
        let address = |asset: &Value| asset.get("url").as_str().map(str::to_owned);
        let binary = find(&asset_name(version)?)?;
        Some(Self {
            binary: address(binary)?,
            size: binary.get("size").as_count().unwrap_or_default(),
            sums: address(find(CHECKSUMS)?)?,
        })
    }
}

struct Release {
    tag: String,
    version: Version,
    /// `YYYY-MM-DD`.
    date: String,
    notes: String,
    /// `None` without a binary for this platform.
    downloads: Option<Assets>,
}

impl Release {
    fn name(&self) -> String {
        let (major, minor, patch) = self.version;
        format!("{major}.{minor}.{patch}")
    }

    /// `None` for drafts, previews and tags that aren't versions.
    fn read(json: &Value) -> Option<Self> {
        let text = |key: &str| json.get(key).as_str().unwrap_or_default();
        if json.get("draft").is_true() || json.get("prerelease").is_true() {
            return None;
        }
        let version = parse_version(text("tag_name"))?;
        let mut release = Self {
            tag: text("tag_name").to_owned(),
            version,
            date: text("published_at").chars().take(10).collect(),
            notes: changes(text("body")).to_owned(),
            downloads: None,
        };
        release.downloads = Assets::read(json.get("assets"), &release.name());
        Some(release)
    }
}

/// What changed, without the downloads that stand above it on GitHub.
fn changes(body: &str) -> &str {
    let after = body.split_once("<!-- changelog -->");
    after.map_or(body, |(_, changes)| changes).trim()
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
    non_interactive(&mut command, None);
    // Credential managers may open a window of their own; a check in the
    // background must not.
    command.env("GCM_INTERACTIVE", "never");
    let out = with_input(command, b"protocol=https\nhost=github.com\n\n").ok()?;
    let answer = String::from_utf8(out.stdout).ok()?;
    let password = answer.lines().find_map(|l| l.strip_prefix("password="))?;
    usable(password.to_owned())
}

fn spawn_with_input(mut command: std::process::Command, input: &[u8]) -> std::io::Result<Child> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input)?;
    }
    Ok(child)
}

fn with_input(command: std::process::Command, input: &[u8]) -> std::io::Result<Output> {
    spawn_with_input(command, input)?.wait_with_output()
}

/// Told how many bytes have arrived; `Break` cancels the download.
type Watch<'a> = &'a mut dyn FnMut(u64) -> ControlFlow<()>;

/// A file to download to.
struct Sink<'a> {
    file: &'a Path,
    watch: Watch<'a>,
}

impl Sink<'_> {
    /// Waits for `curl`, which prints too little to fill its pipes.
    fn wait(&mut self, mut curl: Child) -> Result<Output> {
        while curl.try_wait()?.is_none() {
            let bytes = std::fs::metadata(self.file).map_or(0, |file| file.len());
            if (self.watch)(bytes).is_break() {
                let _ = curl.kill();
                let _ = curl.wait();
                bail!("The download was cancelled");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(curl.wait_with_output()?)
    }
}

struct Response {
    status: u16,
    redirect: String,
    /// Empty when it was written to a file.
    body: Vec<u8>,
}

/// One request without following redirects, so that a token never leaves the
/// server it is for.
fn request(
    url: &str,
    accept: &str,
    token: Option<&str>,
    sink: Option<&mut Sink>,
) -> Result<Response> {
    let mut command = quiet_command("curl");
    command
        .args(curl_basics(url))
        .args(["-sS", "--connect-timeout", "15", "--config", "-"])
        .args(["--write-out", "\n%{http_code} %{redirect_url}", "--output"])
        .arg(sink.as_ref().map_or(Path::new("-"), |sink| sink.file));
    if sink.is_none() {
        command.args(["--max-time", "30"]);
    } else {
        command.args(GIVE_UP_WHEN_QUIET);
    }
    command.args(["--", url]);
    let mut config = format!("header = \"Accept: {accept}\"\n");
    if let Some(token) = token {
        config.push_str(&format!("header = \"Authorization: Bearer {token}\"\n"));
    }
    let curl = match spawn_with_input(command, config.as_bytes()) {
        Ok(curl) => curl,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!("curl isn't installed (or not on PATH), and downloads need it")
        }
        Err(error) => return Err(error).context("Run curl"),
    };
    let out = match sink {
        Some(sink) => sink.wait(curl)?,
        None => curl.wait_with_output()?,
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stderr = stderr.trim();
        if out.status.code() == Some(CURL_WRITE_ERROR) {
            bail!("Can't save the download (is the disk full?): {stderr}");
        }
        bail!("Can't reach GitHub: {stderr}");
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

/// Whether GitHub refused because of too many requests. It uses the same
/// status for what isn't allowed, so only the message tells them apart.
fn is_limited(response: &Response, sink: Option<&Sink>) -> bool {
    let mut message = response.body.clone();
    if let Some(file) = sink.and_then(|sink| std::fs::File::open(sink.file).ok()) {
        let _ = file.take(4096).read_to_end(&mut message);
    }
    response.status == 429 || String::from_utf8_lossy(&message).contains("rate limit")
}

/// Refuses to follow a redirect `from` an encrypted address `to` a plain one.
fn stays_encrypted(from: &str, to: &str) -> Result<()> {
    ensure!(
        to.starts_with("https://") || !from.starts_with("https://"),
        "GitHub sent the download to an unencrypted address"
    );
    Ok(())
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
    fn get(&mut self, url: &str, accept: &str, mut sink: Option<Sink>) -> Result<Vec<u8>> {
        let path = url.strip_prefix(self.base);
        ensure!(
            path.is_some_and(|path| path.starts_with('/')),
            "Unexpected address {url}"
        );
        let mut response = request(url, accept, self.token.as_deref(), sink.as_mut())?;
        if matches!(response.status, 401 | 403 | 404 | 429) && self.token.is_none() {
            self.token = (self.find_token)();
            if self.token.is_some() {
                response = request(url, accept, self.token.as_deref(), sink.as_mut())?;
            }
        }
        if matches!(response.status, 301 | 302 | 307 | 308) {
            stays_encrypted(url, &response.redirect)?;
            response = request(&response.redirect, accept, None, sink.as_mut())?;
        }
        if matches!(response.status, 403 | 429) && is_limited(&response, sink.as_ref()) {
            bail!(
                "GitHub takes only so many requests an hour from one internet connection, and \
                 yours are used up. Try again in an hour"
            );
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

    /// The newest releases, back to at least `since`, the installed one.
    fn releases(&mut self, since: Option<Version>) -> Result<Vec<Release>> {
        const PER_PAGE: usize = 100;
        let mut releases = Vec::new();
        for page in 1.. {
            let url = format!(
                "{}/repos/{}/releases?per_page={PER_PAGE}&page={page}",
                self.base, self.repository
            );
            let body = self.get(&url, "application/vnd.github+json", None)?;
            let json = veyveytool_json::parse(&body).context("Read the list of releases")?;
            let list = json.as_list().context("Read the list of releases")?;
            releases.extend(list.iter().filter_map(Release::read));
            let complete = since.is_none_or(|since| releases.iter().any(|r| r.version <= since));
            if complete || list.len() < PER_PAGE {
                break;
            }
        }
        Ok(releases)
    }

    /// Downloads the binary of `release` to `file` and checks it.
    fn download(&mut self, release: &Release, file: &Path, watch: Watch) -> Result<()> {
        let tag = &release.tag;
        let assets = release
            .downloads
            .as_ref()
            .with_context(|| format!("Release {tag} has no binary for this platform"))?;
        let raw = "application/octet-stream";
        let sums = self.get(&assets.sums, raw, None)?;
        let name = asset_name(&release.name()).unwrap_or_default();
        let sums = String::from_utf8_lossy(&sums);
        let expected = listed_checksum(&sums, &name)
            .with_context(|| format!("Release {tag} lists no checksum for {name}"))?;
        self.get(&assets.binary, raw, Some(Sink { file, watch }))?;
        ensure!(
            checksum(file)?.eq_ignore_ascii_case(expected),
            "The download of {name} is damaged: its checksum differs from the release's. \
             Nothing was changed; try again"
        );
        Ok(())
    }
}

/// A repository on GitHub that publishes releases.
#[derive(Clone, Debug)]
pub struct GitHub {
    /// `owner/name`.
    repository: String,
    api: String,
}

impl GitHub {
    pub fn new(repository: impl Into<String>) -> Self {
        Self {
            repository: repository.into(),
            api: API.into(),
        }
    }

    /// Asks a stand-in for GitHub's API at this address, never signed in.
    pub fn with_api(self, api: impl Into<String>) -> Self {
        Self {
            api: api.into(),
            ..self
        }
    }

    /// Downloads the newest release with a binary for this platform to `file`,
    /// checks it and returns its version.
    ///
    /// `progress` runs several times a second until the download ends;
    /// `Break` cancels it.
    pub fn download_newest(
        &self,
        file: &Path,
        progress: &mut dyn FnMut(Downloaded) -> ControlFlow<()>,
    ) -> Result<String> {
        let mut api = Api {
            base: &self.api,
            repository: &self.repository,
            token: None,
            find_token: if self.api == API { find_token } else { || None },
        };
        let releases = api.releases(None)?;
        let newest = releases
            .iter()
            .filter(|release| release.downloads.is_some())
            .max_by_key(|release| release.version)
            .with_context(|| format!("{} has no release for this system yet", self.repository))?;
        let version = newest.name();
        let total = newest.downloads.as_ref().map_or(0, |assets| assets.size);
        let mut watch = |bytes| {
            progress(Downloaded {
                version: &version,
                bytes,
                total,
            })
        };
        api.download(newest, file, &mut watch)?;
        Ok(version)
    }
}

/// How far [`GitHub::download_newest`] is.
#[derive(Clone, Copy, Debug)]
pub struct Downloaded<'a> {
    pub version: &'a str,
    pub bytes: u64,
    pub total: u64,
}

fn installed(provenance: &Provenance) -> Result<Version> {
    parse_version(&provenance.version)
        .with_context(|| format!("Not a version: {}", provenance.version))
}

pub(crate) fn check(provenance: &Provenance) -> Result<Status> {
    let installed = installed(provenance)?;
    let releases = Api::new(provenance)?.releases(Some(installed))?;
    Ok(newer(releases, installed))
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
    probe_dir_writable(folder).with_context(|| {
        format!(
            "Can't replace {} because its folder isn't writable. Move veyveytool to a folder \
             you own (not Program Files), then update again",
            executable.display()
        )
    })?;
    progress(Step::Fetching);
    let lock = InstallLock::take(&lock_folder(), executable)?;
    let download = download_file(folder)?;
    let release = (api.releases(None)?.into_iter())
        .find(|release| release.tag == tag)
        .with_context(|| format!("There is no release {tag}"))?;
    ensure!(
        release.version > installed(provenance)?,
        "{tag} isn't newer than this build"
    );
    api.download(&release, &download, &mut |_| ControlFlow::Continue(()))?;
    progress(Step::Installing);
    install(&download, executable, &lock)?;
    #[cfg(windows)]
    list_version(folder, &release.name());
    Ok(())
}

/// Corrects the version in Windows' list of installed apps, if setup put the
/// app in `folder` on it.
#[cfg(windows)]
fn list_version(folder: &Path, version: &str) {
    let Ok(entry) = windows_registry::CURRENT_USER
        .options()
        .read()
        .write()
        .open(crate::UNINSTALL_KEY)
    else {
        return;
    };
    if (entry.get_string("InstallLocation")).is_ok_and(|listed| Path::new(&listed) == folder) {
        let _ = entry.set_string("DisplayVersion", version);
    }
}

/// Whether the releases can be read, for the self test.
pub(crate) fn probe(provenance: &Provenance) -> Result<String> {
    let mut api = Api::new(provenance)?;
    let releases = api.releases(None)?;
    let newest = releases.iter().max_by_key(|release| release.version);
    Ok(match newest {
        Some(release) => format!("{} (newest: {})", api.repository, release.name()),
        None => format!("{} (no releases yet)", api.repository),
    })
}

#[cfg(test)]
mod tests;
