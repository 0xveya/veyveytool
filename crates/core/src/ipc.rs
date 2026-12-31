//! Same-user resident command transport over `veyveytool-ipc` (Unix-domain
//! sockets / Windows named pipes). Mutating requests are sent once only.
use crate::service::{Request, Snapshot};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use veyveytool_ipc::{Address, Connection, Limits};

/// Requests (and descriptors) stay small; replies may carry agent JSON.
const MAX_FRAME: usize = 8192;
const MAX_REPLY: usize = 1 << 20;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(40);
/// Connections handled at once: a long command never blocks status probes.
const MAX_CONNECTIONS: usize = 4;

fn limits() -> Limits {
    Limits {
        max_frame: MAX_FRAME,
        io_timeout: IO_TIMEOUT,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub game: String,
    pub pid: Option<u32>,
    pub name: String,
    pub value: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    version: u32,
    token: String,
    command: Option<Command>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    error: Option<String>,
    #[serde(default)]
    output: Option<String>,
    game: Option<String>,
    pid: Option<u32>,
    /// Nobody took the command, so nothing was done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    declined: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    address: Address,
    token: String,
}

fn directory() -> Result<PathBuf> {
    Ok(veyveytool_folders::runtime_dir()
        .or_else(veyveytool_folders::config_dir)
        .context("Find resident endpoint directory")?
        .join("veyveytool")
        .join("residents"))
}

fn read_text(connection: &mut Connection) -> Result<String> {
    Ok(String::from_utf8(connection.read_frame()?)?)
}

fn write_text(connection: &mut Connection, text: &str) -> Result<()> {
    ensure!(
        text.len() <= MAX_REPLY,
        "Resident frame exceeds {MAX_REPLY} bytes"
    );
    connection.write_frame(text.as_bytes())
}

pub struct Server {
    // Dropped first: stops accepting, joins handlers, removes the socket file.
    _transport: veyveytool_ipc::Server,
    path: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("Remove resident endpoint {}: {error}", self.path.display());
        }
    }
}

impl Server {
    pub fn start(
        sender: tokio::sync::mpsc::Sender<Request>,
        updates: tokio::sync::watch::Receiver<Snapshot>,
        own: crate::own::Inbox,
    ) -> Result<Self> {
        let directory = directory()?;
        fs::create_dir_all(&directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
        }
        let stem = format!("resident-{}", std::process::id());
        let address = Address::for_process(&directory, &stem)?;
        if let Address::Socket(socket) = &address {
            // Left by an earlier process with this PID, which has exited.
            let _ = fs::remove_file(socket);
        }
        let (mut transport, listening) = veyveytool_ipc::Server::bind(address.clone())?;
        let mut file = tempfile::Builder::new()
            .prefix(".new-")
            .rand_bytes(32)
            .tempfile_in(&directory)?;
        let token = file
            .path()
            .file_name()
            .context("Resident token")?
            .to_string_lossy()
            .into_owned();
        let endpoint = Endpoint { address, token };
        file.write_all(toml::to_string(&endpoint)?.as_bytes())?;
        let path = directory.join(format!("{stem}.toml"));
        // A descriptor with our PID was left by an earlier process that has exited.
        let _ = fs::remove_file(&path);
        file.persist_noclobber(&path).with_context(|| {
            format!(
                "Create {}; remove a stale file after closing its owner",
                path.display()
            )
        })?;
        let stop = transport.stopping();
        let token = endpoint.token;
        let served = transport.serve(
            listening,
            limits(),
            MAX_CONNECTIONS,
            move |mut connection| {
                if let Err(error) = serve(&mut connection, &token, &sender, &updates, &own, &stop) {
                    let reply = Reply {
                        error: Some(format!("{error:#}")),
                        ..Reply::default()
                    };
                    let _ = toml::to_string(&reply).map(|text| write_text(&mut connection, &text));
                }
            },
            |connection| {
                let reply = Reply {
                    error: Some("Resident is busy; no command was sent. Try again".into()),
                    ..Reply::default()
                };
                let _ = toml::to_string(&reply).map(|text| write_text(connection, &text));
            },
        );
        match served {
            Ok(()) => Ok(Self {
                _transport: transport,
                path,
            }),
            Err(error) => {
                fs::remove_file(&path)?;
                Err(error)
            }
        }
    }
}

struct Cancellation(Arc<AtomicBool>);
impl Drop for Cancellation {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn serve(
    stream: &mut Connection,
    token: &str,
    sender: &tokio::sync::mpsc::Sender<Request>,
    updates: &tokio::sync::watch::Receiver<Snapshot>,
    own: &crate::own::Inbox,
    stop: &AtomicBool,
) -> Result<()> {
    let packet: Packet = toml::from_str(&read_text(stream)?)?;
    ensure!(
        packet.version == 1 && packet.token == token,
        "Invalid resident protocol or credentials"
    );
    let Some(command) = packet.command else {
        let snapshot = updates.borrow();
        let reply = Reply {
            game: snapshot.game.map(|game| crate::route::game_id(game).into()),
            pid: snapshot.pid,
            ..Reply::default()
        };
        return write_text(stream, &toml::to_string(&reply)?);
    };
    ensure!(
        command.name.len() <= 128 && command.value.as_ref().is_none_or(|v| v.len() <= 4096),
        "Command is too long"
    );
    if let Some(name) = crate::own::get(&command.name) {
        let answer = own.ask(name, command.game, command.value);
        let declined = answer.is_none();
        let (output, error) = match answer {
            Some(Ok(output)) => (Some(output), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        let reply = Reply {
            error,
            output,
            declined,
            ..Reply::default()
        };
        return write_text(stream, &toml::to_string(&reply)?);
    }
    let cancel = Cancellation(Arc::new(AtomicBool::new(false)));
    let (reply, receiver) = mpsc::sync_channel(1);
    sender
        .try_send(Request::External {
            command,
            reply,
            cancelled: cancel.0.clone(),
            deadline: Instant::now() + IO_TIMEOUT,
        })
        .context("Resident command queue is busy or stopped")?;
    let deadline = Instant::now() + COMMAND_TIMEOUT;
    let result = loop {
        ensure!(
            !stop.load(Ordering::Acquire),
            "Resident is closing; outcome may be unknown, inspect the game before retrying"
        );
        ensure!(
            Instant::now() < deadline,
            "Resident command timed out; outcome may be unknown, inspect the game before retrying"
        );
        match receiver.recv_timeout(Duration::from_millis(20)) {
            Ok(result) => break result,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                bail!("Resident worker stopped; outcome may be unknown")
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        ensure!(!stream.peer_closed()?, "Command client disconnected");
    };
    let (output, error) = match result {
        Ok(output) => (Some(output).filter(|o| !o.is_empty()), None),
        Err(error) => (None, Some(error)),
    };
    write_text(
        stream,
        &toml::to_string(&Reply {
            error,
            output,
            ..Reply::default()
        })?,
    )
}

/// Whether the owner of `resident-<pid>.toml` has exited, so the descriptor is
/// stale (left behind by a crash or a kill). Only provable on Linux.
fn owner_gone(path: &std::path::Path) -> bool {
    let pid = path
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("resident-"))
        .and_then(|s| s.parse::<u32>().ok());
    cfg!(target_os = "linux")
        && pid.is_some_and(|pid| {
            pid != std::process::id() && !PathBuf::from(format!("/proc/{pid}")).exists()
        })
}

fn exchange(endpoint: &Endpoint, command: Option<Command>, timeout: Duration) -> Result<Reply> {
    let request = toml::to_string(&Packet {
        version: 1,
        token: endpoint.token.clone(),
        command,
    })?;
    let reply = veyveytool_ipc::request(
        &endpoint.address,
        limits(),
        request.as_bytes(),
        timeout,
        MAX_REPLY,
    )
    .context("Connect to resident")?;
    toml::from_str(std::str::from_utf8(&reply)?).context("Decode resident reply")
}

/// Resident descriptors are `resident-<pid>.toml` (sockets sit next to them).
fn is_descriptor(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|e| e == "toml")
        && path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("resident-"))
}

/// Removes a dead resident's descriptor and socket file.
fn remove_stale(path: &std::path::Path) {
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(path.with_extension("sock"));
}

/// Discover without mutating; send exactly one command to the matching resident.
/// A dead or mismatched resident is an error, never a reason to attach independently.
pub fn forward(command: Command) -> Result<bool> {
    Ok(forward_output(command)?.is_some())
}

/// Like [`forward`], returning the command's output (`Some("")` for plain
/// actions) or `None` when no resident workspace is running.
pub fn forward_output(command: Command) -> Result<Option<String>> {
    match forward_to_resident(command)? {
        Forwarded::NoResident => Ok(None),
        Forwarded::NoMatch => {
            bail!("No matching attached resident. Attach the selected game/PID in veyveytool first")
        }
        Forwarded::Done(output) => Ok(Some(output)),
    }
}

/// What happened to a forwarded command. Errors from [`forward_to_resident`] mean the
/// command may or may not have run; callers must not retry or fall back after one.
#[derive(Debug, PartialEq, Eq)]
pub enum Forwarded {
    /// No resident workspace is running; nothing was sent.
    NoResident,
    /// Residents run, but none is attached to this game/PID; nothing was sent.
    NoMatch,
    /// The resident ran the command and returned its output.
    Done(String),
}

pub fn forward_to_resident(command: Command) -> Result<Forwarded> {
    forward_in(&directory()?, command)
}

/// Have a window run a command of its own, best the one attached to its game. `None`
/// if there's none that can, and nothing was done.
pub fn forward_own(command: Command) -> Result<Option<veyveytool_saves::Answer>> {
    forward_own_in(&directory()?, &command)
}

/// Send an unattached service command (such as `@launch`, `@stop-game`, or
/// `@restart-game`) to any running veyveytool window, preferring one already on
/// `command.game` or idle. Returns `Ok(None)` when no window is open.
pub fn forward_any_resident(command: Command) -> Result<Option<String>> {
    forward_any_resident_in(&directory()?, &command)
}

fn forward_any_resident_in(
    directory: &std::path::Path,
    command: &Command,
) -> Result<Option<String>> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut windows = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_descriptor(&path) {
            continue;
        }
        if owner_gone(&path) {
            remove_stale(&path);
            continue;
        }
        let Some(endpoint) = fs::read_to_string(&path)
            .ok()
            .and_then(|text| toml::from_str::<Endpoint>(&text).ok())
        else {
            continue;
        };
        if let Ok(probe) = exchange(&endpoint, None, IO_TIMEOUT)
            && probe.error.is_none()
        {
            let rank = if probe.game.as_deref() == Some(&command.game) {
                0u8
            } else if probe.pid.is_none() {
                1u8
            } else {
                2u8
            };
            windows.push((rank, endpoint));
        }
    }
    windows.sort_by_key(|(rank, _)| *rank);
    let Some((_, endpoint)) = windows.into_iter().next() else {
        return Ok(None);
    };
    let reply = exchange(
        &endpoint,
        Some(command.clone()),
        COMMAND_TIMEOUT + IO_TIMEOUT,
    )
    .context("The veyveytool window didn't answer")?;
    if let Some(error) = reply.error {
        bail!("{error}");
    }
    Ok(Some(reply.output.unwrap_or_default()))
}

fn forward_own_in(
    directory: &std::path::Path,
    command: &Command,
) -> Result<Option<veyveytool_saves::Answer>> {
    let mut windows = Vec::new();
    for path in fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = path.path();
        if !is_descriptor(&path) || owner_gone(&path) {
            continue;
        }
        // One that can't be asked is no reason to do nothing.
        let Some(endpoint) = fs::read_to_string(&path)
            .ok()
            .and_then(|text| toml::from_str::<Endpoint>(&text).ok())
        else {
            continue;
        };
        if let Ok(probe) = exchange(&endpoint, None, IO_TIMEOUT)
            && probe.error.is_none()
        {
            let attached = probe.pid.is_some() && probe.game.as_deref() == Some(&command.game);
            windows.push((!attached, endpoint));
        }
    }
    windows.sort_by_key(|(other, _)| *other);
    for (_, endpoint) in windows {
        let reply = exchange(
            &endpoint,
            Some(command.clone()),
            COMMAND_TIMEOUT + IO_TIMEOUT,
        )
        .context("The veyveytool window didn't answer; look at it before trying again")?;
        if !reply.declined {
            return Ok(Some(match reply.error {
                Some(error) => Err(error),
                None => Ok(reply.output.unwrap_or_default()),
            }));
        }
    }
    Ok(None)
}

fn forward_in(directory: &std::path::Path, command: Command) -> Result<Forwarded> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Forwarded::NoResident);
        }
        Err(error) => return Err(error.into()),
    };
    let mut found = Vec::new();
    let mut any = false;
    let mut count = 0;
    for entry in entries {
        let path = entry?.path();
        if !is_descriptor(&path) {
            continue;
        }
        if owner_gone(&path) {
            // A crashed or killed workspace cannot answer; forget it.
            remove_stale(&path);
            continue;
        }
        count += 1;
        ensure!(
            count <= 16,
            "Too many resident workspaces; close unused workspaces"
        );
        any = true;
        ensure!(
            fs::metadata(&path)?.len() <= MAX_FRAME as u64,
            "Invalid resident descriptor {}",
            path.display()
        );
        let endpoint: Endpoint =
            toml::from_str(&fs::read_to_string(&path)?).with_context(|| {
                format!(
                    "Resident {} uses another protocol version; restart that veyveytool",
                    path.display()
                )
            })?;
        let probe = exchange(&endpoint, None, IO_TIMEOUT).with_context(|| format!("Resident {} is unreachable; no command was sent. Close its owner or remove the stale descriptor", path.display()))?;
        if let Some(error) = probe.error {
            bail!(
                "Resident {} rejected the status request; no command was sent: {error}",
                path.display()
            );
        }
        if probe.game.as_deref() == Some(&command.game)
            && probe.pid.is_some()
            && command.pid.is_none_or(|pid| probe.pid == Some(pid))
        {
            found.push(endpoint);
        }
    }
    if !any {
        return Ok(Forwarded::NoResident);
    }
    if found.is_empty() {
        return Ok(Forwarded::NoMatch);
    }
    ensure!(
        found.len() == 1,
        "Multiple matching residents; supply --pid"
    );
    let reply = exchange(&found[0], Some(command), COMMAND_TIMEOUT + IO_TIMEOUT)
        .context("Resident command response failed; outcome may be unknown. Inspect the game before retrying")?;
    if let Some(error) = reply.error {
        bail!("{error}");
    }
    Ok(Forwarded::Done(reply.output.unwrap_or_default()))
}

/// Games and PIDs of every running resident workspace (attached or not).
pub fn residents() -> Result<Vec<(Option<String>, Option<u32>)>> {
    let directory = directory()?;
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(&directory) else {
        return Ok(found);
    };
    // Count descriptors only: socket files sit next to them.
    for path in entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_descriptor(path))
        .take(16)
    {
        if owner_gone(&path) {
            remove_stale(&path);
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(endpoint) = toml::from_str::<Endpoint>(&text) else {
            continue;
        };
        if let Ok(probe) = exchange(&endpoint, None, IO_TIMEOUT) {
            found.push((probe.game, probe.pid));
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resident_transport_rejects_bad_credentials_and_cleans_up() {
        let (sender, mut commands) = tokio::sync::mpsc::channel(1);
        let (_updates, snapshots) = tokio::sync::watch::channel(Snapshot::default());
        let server = Server::start(sender, snapshots, Default::default()).unwrap();
        let path = server.path.clone();
        let endpoint: Endpoint = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(exchange(&endpoint, None, IO_TIMEOUT).unwrap().pid.is_none());
        let invalid = Endpoint {
            token: "invalid".into(),
            ..endpoint
        };
        let reply = exchange(
            &invalid,
            Some(Command {
                game: "dark-souls-1".into(),
                pid: None,
                name: "no-death".into(),
                value: Some("on".into()),
            }),
            IO_TIMEOUT,
        )
        .unwrap();
        assert!(reply.error.unwrap().contains("credentials"));
        assert!(matches!(
            commands.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        let oversized = veyveytool_ipc::request(
            &invalid.address,
            limits(),
            &vec![b'a'; MAX_FRAME + 1],
            IO_TIMEOUT,
            MAX_REPLY,
        )
        .unwrap();
        let reply: Reply = toml::from_str(std::str::from_utf8(&oversized).unwrap()).unwrap();
        assert!(reply.error.unwrap().contains("exceeds"));
        drop(server);
        assert!(!path.exists());
        if let Address::Socket(socket) = &invalid.address {
            assert!(!socket.exists(), "socket file removed");
        }
        assert!(veyveytool_ipc::connect(&invalid.address, limits()).is_err());
    }

    /// A fake resident that answers each connection with the next reply in `replies`
    /// (`None` drops the connection without answering) and counts the commands it got.
    fn fake_resident(
        directory: &std::path::Path,
        replies: Vec<Option<Reply>>,
    ) -> (
        veyveytool_ipc::Server,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) {
        let stem = format!("resident-{}", std::process::id());
        let address = Address::for_process(directory, &stem).unwrap();
        let (mut server, listening) = veyveytool_ipc::Server::bind(address.clone()).unwrap();
        let endpoint = Endpoint {
            address,
            token: "t".into(),
        };
        fs::write(
            directory.join(format!("{stem}.toml")),
            toml::to_string(&endpoint).unwrap(),
        )
        .unwrap();
        let commands = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = commands.clone();
        let replies = std::sync::Mutex::new(std::collections::VecDeque::from(replies));
        server
            .serve(
                listening,
                limits(),
                MAX_CONNECTIONS,
                move |mut connection| {
                    let packet: Packet =
                        toml::from_str(&read_text(&mut connection).unwrap()).unwrap();
                    if packet.command.is_some() {
                        seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                    if let Some(Some(reply)) = replies.lock().unwrap().pop_front() {
                        write_text(&mut connection, &toml::to_string(&reply).unwrap()).unwrap();
                    }
                },
                |_| {},
            )
            .unwrap();
        (server, commands)
    }

    fn command() -> Command {
        Command {
            game: "dark-souls-1".into(),
            pid: None,
            name: "no-death".into(),
            value: Some("on".into()),
        }
    }

    #[test]
    fn own_commands_go_to_a_window_or_back() {
        let saves = || Command {
            game: String::new(),
            name: crate::saves::COMMAND.into(),
            ..command()
        };
        let probe = || Some(Reply::default());
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(forward_own_in(dir.path(), &saves()).unwrap(), None);
        let declined = Reply {
            declined: true,
            ..Default::default()
        };
        let failed = Reply {
            error: Some("no save is active".into()),
            ..Default::default()
        };
        let (_server, commands) = fake_resident(
            dir.path(),
            vec![probe(), Some(declined), probe(), Some(failed), None],
        );
        assert_eq!(forward_own_in(dir.path(), &saves()).unwrap(), None);
        assert_eq!(
            forward_own_in(dir.path(), &saves()).unwrap(),
            Some(Err("no save is active".into()))
        );
        // A window that can't even say what it's attached to is passed over.
        assert_eq!(forward_own_in(dir.path(), &saves()).unwrap(), None);
        assert_eq!(commands.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[test]
    fn rejected_probe_is_an_error_not_a_missing_resident() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, commands) = fake_resident(
            dir.path(),
            vec![Some(Reply {
                error: Some("Invalid resident credentials".into()),
                ..Default::default()
            })],
        );
        let error = forward_in(dir.path(), command()).unwrap_err().to_string();
        assert!(error.contains("rejected the status request"), "{error}");
        assert_eq!(commands.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[test]
    fn lost_reply_after_dispatch_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        let attached = Reply {
            game: Some("dark-souls-1".into()),
            pid: Some(42),
            ..Default::default()
        };
        let (_server, commands) = fake_resident(dir.path(), vec![Some(attached), None]);
        let error = format!("{:#}", forward_in(dir.path(), command()).unwrap_err());
        assert!(error.contains("outcome may be unknown"), "{error}");
        assert_eq!(commands.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn residents_for_other_games_send_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let other = Reply {
            game: Some("elden-ring".into()),
            pid: Some(42),
            ..Default::default()
        };
        let (_server, commands) = fake_resident(dir.path(), vec![Some(other)]);
        assert_eq!(
            forward_in(dir.path(), command()).unwrap(),
            Forwarded::NoMatch
        );
        assert_eq!(commands.load(std::sync::atomic::Ordering::SeqCst), 0);
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(
            forward_in(empty.path(), command()).unwrap(),
            Forwarded::NoResident
        );
    }
}
