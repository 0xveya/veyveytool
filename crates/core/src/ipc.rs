//! Same-user resident command transport. Mutating requests are sent once only.
use crate::service::{Request, Snapshot};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// Requests (and descriptors) stay small; replies may carry agent JSON.
const MAX_FRAME: usize = 8192;
const MAX_REPLY: usize = 1 << 20;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(40);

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
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    address: SocketAddr,
    token: String,
}

fn directory() -> Result<PathBuf> {
    Ok(dirs::runtime_dir()
        .or_else(dirs::config_dir)
        .context("Find resident endpoint directory")?
        .join("veyveytool")
        .join("residents"))
}

fn read_frame(stream: &mut TcpStream, timeout: Duration) -> Result<String> {
    read_frame_max(stream, timeout, MAX_FRAME)
}

fn read_frame_max(stream: &mut TcpStream, timeout: Duration, max: usize) -> Result<String> {
    let deadline = Instant::now() + timeout;
    fn read_until(stream: &mut TcpStream, mut bytes: &mut [u8], deadline: Instant) -> Result<()> {
        while !bytes.is_empty() {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .context("Resident read timed out")?;
            stream.set_read_timeout(Some(remaining))?;
            let count = stream.read(bytes).context("Read resident connection")?;
            ensure!(count != 0, "Resident connection closed");
            bytes = &mut bytes[count..];
        }
        Ok(())
    }
    let mut length = [0u8; 4];
    read_until(stream, &mut length, deadline)?;
    let length = u32::from_be_bytes(length) as usize;
    ensure!(length <= max, "Resident frame exceeds {max} bytes");
    let mut bytes = vec![0; length];
    read_until(stream, &mut bytes, deadline)?;
    Ok(String::from_utf8(bytes)?)
}

fn write_frame(stream: &mut TcpStream, text: &str) -> Result<()> {
    ensure!(
        text.len() <= MAX_REPLY,
        "Resident frame exceeds {MAX_REPLY} bytes"
    );
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(&(text.len() as u32).to_be_bytes())?;
    stream.write_all(text.as_bytes())?;
    Ok(())
}

pub struct Server {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    path: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("Resident command listener terminated unexpectedly");
        }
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
    ) -> Result<Self> {
        let directory = directory()?;
        fs::create_dir_all(&directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
        }
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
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
        let endpoint = Endpoint {
            address: listener.local_addr()?,
            token,
        };
        file.write_all(toml::to_string(&endpoint)?.as_bytes())?;
        file.as_file().sync_all()?;
        let path = directory.join(format!("resident-{}.toml", std::process::id()));
        file.persist_noclobber(&path).with_context(|| {
            format!(
                "Create {}; remove a stale file after closing its owner",
                path.display()
            )
        })?;
        let stop = Arc::new(AtomicBool::new(false));
        let listener_stop = stop.clone();
        let thread = thread::Builder::new()
            .name("veyveytool-commands".into())
            .spawn(move || {
                while !listener_stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            if let Err(error) = serve(
                                &mut stream,
                                &endpoint.token,
                                &sender,
                                &updates,
                                &listener_stop,
                            ) {
                                let reply = Reply {
                                    error: Some(format!("{error:#}")),
                                    ..Reply::default()
                                };
                                let _ = toml::to_string(&reply)
                                    .map(|text| write_frame(&mut stream, &text));
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(20))
                        }
                        Err(error) => {
                            eprintln!("Accept resident command: {error}");
                            break;
                        }
                    }
                }
            });
        match thread {
            Ok(thread) => Ok(Self {
                stop,
                thread: Some(thread),
                path,
            }),
            Err(error) => {
                fs::remove_file(&path)?;
                Err(error.into())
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
    stream: &mut TcpStream,
    token: &str,
    sender: &tokio::sync::mpsc::Sender<Request>,
    updates: &tokio::sync::watch::Receiver<Snapshot>,
    stop: &AtomicBool,
) -> Result<()> {
    let packet: Packet = toml::from_str(&read_frame(stream, IO_TIMEOUT)?)?;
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
        return write_frame(stream, &toml::to_string(&reply)?);
    };
    ensure!(
        command.name.len() <= 128 && command.value.as_ref().is_none_or(|v| v.len() <= 4096),
        "Command is too long"
    );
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
    stream.set_nonblocking(true)?;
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
        let mut byte = [0u8];
        match stream.peek(&mut byte) {
            Ok(0) => bail!("Command client disconnected"),
            Ok(_) => bail!("Unexpected second command packet"),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error.into()),
        }
    };
    stream.set_nonblocking(false)?;
    let (output, error) = match result {
        Ok(output) => (Some(output).filter(|o| !o.is_empty()), None),
        Err(error) => (None, Some(error)),
    };
    write_frame(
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
    ensure!(
        endpoint.address.ip().is_loopback(),
        "Resident endpoint is not loopback"
    );
    let mut stream =
        TcpStream::connect_timeout(&endpoint.address, IO_TIMEOUT).context("Connect to resident")?;
    write_frame(
        &mut stream,
        &toml::to_string(&Packet {
            version: 1,
            token: endpoint.token.clone(),
            command,
        })?,
    )?;
    toml::from_str(&read_frame_max(&mut stream, timeout, MAX_REPLY)?)
        .context("Decode resident reply")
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
        if !path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("resident-"))
        {
            continue;
        }
        if owner_gone(&path) {
            // A crashed or killed workspace cannot answer; forget it.
            let _ = fs::remove_file(&path);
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
        let endpoint: Endpoint = toml::from_str(&fs::read_to_string(&path)?)?;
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
    for entry in entries.flatten().take(16) {
        let path = entry.path();
        if !path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("resident-"))
        {
            continue;
        }
        if owner_gone(&path) {
            let _ = fs::remove_file(&path);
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
        let server = Server::start(sender, snapshots).unwrap();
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
        let mut stream = TcpStream::connect(invalid.address).unwrap();
        stream
            .write_all(&((MAX_FRAME + 1) as u32).to_be_bytes())
            .unwrap();
        let reply: Reply = toml::from_str(&read_frame(&mut stream, IO_TIMEOUT).unwrap()).unwrap();
        assert!(reply.error.unwrap().contains("exceeds"));
        drop(server);
        assert!(!path.exists());
        assert!(TcpStream::connect(invalid.address).is_err());
    }

    /// A fake resident that answers each connection with the next reply in `replies`
    /// (`None` drops the connection without answering) and counts the commands it got.
    fn fake_resident(
        directory: &std::path::Path,
        replies: Vec<Option<Reply>>,
    ) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let endpoint = Endpoint {
            address: listener.local_addr().unwrap(),
            token: "t".into(),
        };
        fs::write(
            directory.join(format!("resident-{}.toml", std::process::id())),
            toml::to_string(&endpoint).unwrap(),
        )
        .unwrap();
        let commands = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = commands.clone();
        std::thread::spawn(move || {
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let packet: Packet =
                    toml::from_str(&read_frame(&mut stream, IO_TIMEOUT).unwrap()).unwrap();
                if packet.command.is_some() {
                    seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                if let Some(reply) = reply {
                    write_frame(&mut stream, &toml::to_string(&reply).unwrap()).unwrap();
                }
            }
        });
        commands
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
    fn rejected_probe_is_an_error_not_a_missing_resident() {
        let dir = tempfile::tempdir().unwrap();
        let commands = fake_resident(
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
        let commands = fake_resident(dir.path(), vec![Some(attached), None]);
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
        let commands = fake_resident(dir.path(), vec![Some(other)]);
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
