//! Same-user local IPC for veyveytool's resident workspace and its CLI/hotkey
//! clients.
//!
//! The transport is a Unix-domain socket on Unix (a socket file in an
//! owner-only directory) and a named pipe on Windows (owner-only DACL), both
//! through `interprocess`'s Tokio streams so every connect, read and write has
//! a real deadline on both platforms. Messages are length-prefixed frames
//! (4-byte big-endian length) with explicit size limits. The server handles a
//! bounded number of connections at once, so a long-running command never
//! blocks a status probe. What the frames contain (commands, credentials,
//! attachment identity) is up to the caller.
//!
//! The API is synchronous: handlers run on their own threads and clients are
//! plain functions, so callers don't need an async runtime.
use anyhow::{Context, Result, bail, ensure};
use interprocess::local_socket::tokio::{Listener, Stream, prelude::*};
use interprocess::local_socket::{ListenerOptions, Name};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Unix socket paths longer than this don't fit `sockaddr_un` everywhere.
const MAX_SOCKET_PATH: usize = 100;

/// Where a server listens. Stored in descriptor files, so it is serializable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Address {
    /// A Unix-domain socket file.
    Socket(PathBuf),
    /// A Windows named pipe name (without the `\\.\pipe\` prefix).
    Pipe(String),
}

impl std::fmt::Display for Address {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Socket(path) => write!(f, "{}", path.display()),
            Self::Pipe(name) => write!(f, r"\\.\pipe\{name}"),
        }
    }
}

impl Address {
    /// A per-process address: a socket file in `directory` on Unix (or, when that
    /// path is too long for a socket, in a short owner-only directory under the
    /// temp dir), a pipe named after `stem` and a random suffix on Windows.
    pub fn for_process(directory: &Path, stem: &str) -> Result<Self> {
        if cfg!(windows) {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            return Ok(Self::Pipe(format!("veyveytool-{stem}-{nonce:x}")));
        }
        let socket = directory.join(format!("{stem}.sock"));
        if socket.as_os_str().len() <= MAX_SOCKET_PATH {
            return Ok(Self::Socket(socket));
        }
        let short = short_directory(directory)?;
        Ok(Self::Socket(short.join(format!("{stem}.sock"))))
    }

    fn name(&self) -> Result<Name<'_>> {
        Ok(match self {
            Self::Socket(path) => path
                .as_os_str()
                .to_fs_name::<interprocess::local_socket::GenericFilePath>()?,
            Self::Pipe(name) => name
                .as_str()
                .to_ns_name::<interprocess::local_socket::GenericNamespaced>()?,
        })
    }
}

/// `<temp>/vt-<hash of directory>`, created owner-only (and checked to be ours).
fn short_directory(directory: &Path) -> Result<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    directory.hash(&mut hasher);
    let short = std::env::temp_dir().join(format!("vt-{:016x}", hasher.finish()));
    match std::fs::create_dir(&short) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error).with_context(|| format!("Create {}", short.display())),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let mine = std::fs::metadata(directory)?.uid();
        let meta = std::fs::symlink_metadata(&short)?;
        ensure!(
            meta.is_dir() && meta.uid() == mine,
            "{} is not a directory owned by this user",
            short.display()
        );
        std::fs::set_permissions(&short, std::fs::Permissions::from_mode(0o700))?;
    }
    ensure!(
        short.as_os_str().len() + 32 <= MAX_SOCKET_PATH,
        "Temp directory path is too long for a socket"
    );
    Ok(short)
}

/// Size and time limits for one connection.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Largest frame accepted from the peer.
    pub max_frame: usize,
    /// Deadline for connecting, and for reading or writing one whole frame.
    pub io_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_frame: 8192,
            io_timeout: Duration::from_secs(2),
        }
    }
}

/// A runtime that shuts down in the background when dropped, so dropping it
/// never blocks (on a lingering blocking task) or panics inside async code.
struct Runtime(Option<tokio::runtime::Runtime>);

impl Runtime {
    fn get(&self) -> &tokio::runtime::Runtime {
        self.0.as_ref().expect("runtime present until drop")
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// How a connection runs its I/O: a client owns a small runtime; server
/// handlers share the server's.
enum Exec {
    Own(Runtime),
    Shared(tokio::runtime::Handle),
}

impl Exec {
    fn block_on<F: std::future::Future>(&self, future: F) -> F::Output {
        match self {
            Self::Own(runtime) => runtime.get().block_on(future),
            Self::Shared(handle) => handle.block_on(future),
        }
    }
}

/// One accepted or connected stream.
pub struct Connection {
    stream: Stream,
    exec: Exec,
    limits: Limits,
}

impl Connection {
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Reads one frame within one `limits.io_timeout` deadline, refusing frames
    /// over `max` bytes before allocating them.
    pub fn read_frame_max(&mut self, max: usize) -> Result<Vec<u8>> {
        let deadline = tokio::time::Instant::now() + self.limits.io_timeout;
        let stream = &mut self.stream;
        self.exec.block_on(async {
            tokio::time::timeout_at(deadline, async {
                let mut length = [0u8; 4];
                stream
                    .read_exact(&mut length)
                    .await
                    .context("Read IPC frame")?;
                let length = u32::from_be_bytes(length) as usize;
                ensure!(length <= max, "IPC frame of {length} bytes exceeds {max}");
                let mut bytes = vec![0; length];
                stream
                    .read_exact(&mut bytes)
                    .await
                    .context("Read IPC frame")?;
                Ok(bytes)
            })
            .await
            .map_err(|_| anyhow::anyhow!("IPC read timed out"))?
        })
    }

    pub fn read_frame(&mut self) -> Result<Vec<u8>> {
        self.read_frame_max(self.limits.max_frame)
    }

    /// Writes one frame within one `limits.io_timeout` deadline (header and
    /// payload together, however slowly the peer reads).
    pub fn write_frame(&mut self, bytes: &[u8]) -> Result<()> {
        let length = u32::try_from(bytes.len()).context("IPC frame is too large")?;
        let timeout = self.limits.io_timeout;
        let stream = &mut self.stream;
        self.exec.block_on(async {
            tokio::time::timeout(timeout, async {
                stream.write_all(&length.to_be_bytes()).await?;
                stream.write_all(bytes).await?;
                stream.flush().await
            })
            .await
            .map_err(|_| anyhow::anyhow!("IPC write timed out"))?
            .context("Write IPC frame")
        })
    }

    /// While waiting for a long command: `Ok(true)` if the peer hung up, an
    /// error if it sent anything (a second request is a protocol error). An
    /// idle peer (an empty pipe or socket) is still connected.
    pub fn peer_closed(&mut self) -> Result<bool> {
        let stream = &mut self.stream;
        self.exec.block_on(async {
            let mut byte = [0u8];
            match tokio::time::timeout(Duration::from_millis(1), stream.read(&mut byte)).await {
                Err(_) => Ok(false),
                Ok(Ok(0)) => Ok(true),
                Ok(Ok(_)) => bail!("Unexpected data while a request is running"),
                Ok(Err(error))
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
                    ) =>
                {
                    Ok(true)
                }
                Ok(Err(error)) => Err(error.into()),
            }
        })
    }
}

fn client_runtime() -> Result<Runtime> {
    Ok(Runtime(Some(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?,
    )))
}

/// Windows: wait (bounded) for a free pipe instance before connecting, so the
/// connect itself doesn't start an unbounded wait for a busy server.
#[cfg(windows)]
fn wait_for_pipe(address: &Address, timeout: Duration) -> Result<()> {
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
    let Address::Pipe(name) = address else {
        return Ok(());
    };
    let path = widestring::U16CString::from_str(format!(r"\\.\pipe\{name}"))?;
    let millis = u32::try_from(timeout.as_millis())
        .unwrap_or(u32::MAX)
        .max(1);
    // SAFETY: `path` is a valid NUL-terminated UTF-16 string for the call.
    let ok = unsafe { WaitNamedPipeW(path.as_ptr(), millis) };
    ensure!(
        ok != 0,
        "{address} is not available: {}",
        std::io::Error::last_os_error()
    );
    Ok(())
}

#[cfg(not(windows))]
fn wait_for_pipe(_: &Address, _: Duration) -> Result<()> {
    Ok(())
}

/// Connects within `limits.io_timeout`; a missing or dead endpoint fails at once.
pub fn connect(address: &Address, limits: Limits) -> Result<Connection> {
    // One deadline for waiting on a free pipe instance and connecting.
    let deadline = Instant::now() + limits.io_timeout;
    wait_for_pipe(address, limits.io_timeout)?;
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .with_context(|| format!("Connect to {address} timed out"))?;
    let runtime = client_runtime()?;
    let name = address.name()?;
    let stream = runtime
        .get()
        .block_on(async { tokio::time::timeout(remaining, Stream::connect(name)).await })
        .map_err(|_| anyhow::anyhow!("Connect to {address} timed out"))?
        .with_context(|| format!("Connect to {address}"))?;
    Ok(Connection {
        stream,
        exec: Exec::Own(runtime),
        limits,
    })
}

/// Connects, sends one request frame and reads one reply frame of at most
/// `max_reply` bytes within `reply_timeout`. Safe to call from inside an async
/// runtime (the exchange then runs on its own thread).
pub fn request(
    address: &Address,
    limits: Limits,
    frame: &[u8],
    reply_timeout: Duration,
    max_reply: usize,
) -> Result<Vec<u8>> {
    let exchange = |address: &Address, frame: &[u8]| -> Result<Vec<u8>> {
        let mut connection = connect(address, limits)?;
        let sent = connection.write_frame(frame);
        connection.limits.io_timeout = reply_timeout;
        // A busy server replies and hangs up without reading the request, which
        // can fail the write. Its reply is still there.
        match (connection.read_frame_max(max_reply), sent) {
            (Err(_), Err(unsent)) => Err(unsent),
            (reply, _) => reply,
        }
    };
    if tokio::runtime::Handle::try_current().is_err() {
        return exchange(address, frame);
    }
    let address = address.clone();
    let frame = frame.to_vec();
    thread::scope(|scope| {
        scope
            .spawn(move || exchange(&address, &frame))
            .join()
            .map_err(|_| anyhow::anyhow!("IPC client thread panicked"))?
    })
}

/// A listening endpoint. Dropping it stops the accept loop, waits for the
/// connection handlers (they see `stopping()` and finish) and removes a socket
/// file. Safe to drop from inside an async runtime.
pub struct Server {
    address: Address,
    stop: Arc<AtomicBool>,
    // Dropped after the accept thread is joined (see `Drop`).
    runtime: Option<Runtime>,
    thread: Option<thread::JoinHandle<()>>,
}

/// A bound listener not yet serving.
pub struct Listening(Listener);

impl Server {
    /// Binds `address` (owner-only: a 0600 socket file in the caller's directory
    /// on Unix, an owner-only DACL on Windows). An existing socket file is
    /// refused rather than taken over.
    pub fn bind(address: Address) -> Result<(Self, Listening)> {
        // Guarded at once: an early error return must not drop it inside async code.
        let runtime = Runtime(Some(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("veyveytool-ipc-io")
                .enable_all()
                .build()?,
        ));
        let listener = {
            let _context = runtime.get().enter();
            let options = ListenerOptions::new().name(address.name()?);
            #[cfg(windows)]
            let options = {
                use interprocess::os::windows::local_socket::ListenerOptionsExt;
                use interprocess::os::windows::security_descriptor::SecurityDescriptor;
                // Protected DACL: full access for the pipe's owner only.
                let sddl = widestring::U16CString::from_str("D:P(A;;GA;;;OW)")?;
                options.security_descriptor(SecurityDescriptor::deserialize(&sddl)?)
            };
            options
                .create_tokio()
                .with_context(|| format!("Listen on {address}"))?
        };
        #[cfg(unix)]
        if let Address::Socket(path) = &address {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok((
            Self {
                address,
                stop: Arc::new(AtomicBool::new(false)),
                runtime: Some(runtime),
                thread: None,
            },
            Listening(listener),
        ))
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    /// Set when the server is shutting down; handlers poll it during long waits.
    pub fn stopping(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    /// Accepts connections and runs `handle` for each on its own thread, at
    /// most `max_concurrent` at once. Over the limit, `busy` writes a reply and
    /// the connection closes.
    pub fn serve(
        &mut self,
        listening: Listening,
        limits: Limits,
        max_concurrent: usize,
        handle: impl Fn(Connection) + Send + Sync + 'static,
        busy: impl Fn(&mut Connection) + Send + Sync + 'static,
    ) -> Result<()> {
        let runtime = self
            .runtime
            .as_ref()
            .context("IPC server stopped")?
            .get()
            .handle()
            .clone();
        let stop = self.stop.clone();
        let active = Arc::new(AtomicUsize::new(0));
        let handle = Arc::new(handle);
        let thread = thread::Builder::new()
            .name("veyveytool-ipc".into())
            .spawn(move || {
                let mut workers: Vec<thread::JoinHandle<()>> = Vec::new();
                while !stop.load(Ordering::Acquire) {
                    let accepted = runtime.block_on(async {
                        tokio::time::timeout(Duration::from_millis(50), listening.0.accept()).await
                    });
                    let stream = match accepted {
                        Err(_) => continue,
                        Ok(Ok(stream)) => stream,
                        Ok(Err(error)) => {
                            eprintln!("Accept IPC connection: {error}");
                            thread::sleep(Duration::from_millis(100));
                            continue;
                        }
                    };
                    let mut connection = Connection {
                        stream,
                        exec: Exec::Shared(runtime.clone()),
                        limits,
                    };
                    workers.retain(|w| !w.is_finished());
                    if active.load(Ordering::Acquire) >= max_concurrent {
                        busy(&mut connection);
                        continue;
                    }
                    active.fetch_add(1, Ordering::AcqRel);
                    let handle = handle.clone();
                    let active = active.clone();
                    let worker = thread::Builder::new()
                        .name("veyveytool-ipc-conn".into())
                        .spawn(move || {
                            struct Done(Arc<AtomicUsize>);
                            impl Drop for Done {
                                fn drop(&mut self) {
                                    self.0.fetch_sub(1, Ordering::AcqRel);
                                }
                            }
                            let _done = Done(active);
                            handle(connection);
                        });
                    match worker {
                        Ok(worker) => workers.push(worker),
                        Err(error) => eprintln!("IPC connection thread: {error}"),
                    }
                }
                for worker in workers {
                    let _ = worker.join();
                }
            })?;
        self.thread = Some(thread);
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let started = Instant::now();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("IPC listener terminated unexpectedly");
        }
        if started.elapsed() > Duration::from_secs(5) {
            eprintln!("IPC shutdown waited {:?} for handlers", started.elapsed());
        }
        // Waits, because until the runtime is gone Windows can still let a client
        // connect to the pipe. On its own thread, because blocking on a runtime
        // inside async code panics.
        if let Some(runtime) = self.runtime.take().and_then(|mut runtime| runtime.0.take()) {
            let stopped = thread::Builder::new()
                .name("veyveytool-ipc-stop".into())
                .spawn(move || runtime.shutdown_timeout(Duration::from_secs(1)))
                .map(thread::JoinHandle::join);
            if !matches!(stopped, Ok(Ok(()))) {
                eprintln!("IPC runtime didn't stop cleanly");
            }
        }
        if let Address::Socket(path) = &self.address
            && let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("Remove {}: {error}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(dir: &Path, stem: &str) -> Address {
        Address::for_process(dir, stem).unwrap()
    }

    fn echo(dir: &Path, stem: &str, max: usize) -> Result<Server> {
        let (mut server, listening) = Server::bind(address(dir, stem))?;
        server.serve(
            listening,
            Limits::default(),
            max,
            |mut connection| {
                if let Ok(frame) = connection.read_frame() {
                    if frame == b"slow" {
                        thread::sleep(Duration::from_millis(800));
                    }
                    let _ = connection.write_frame(&frame);
                }
            },
            |connection| {
                let _ = connection.write_frame(b"busy");
            },
        )?;
        Ok(server)
    }

    #[test]
    fn frames_round_trip_and_limits_hold() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let server = echo(dir.path(), "echo", 4)?;
        let reply = request(
            server.address(),
            Limits::default(),
            b"hello",
            Duration::from_secs(2),
            64,
        )?;
        assert_eq!(reply, b"hello");
        // A reply over the client's limit is refused before allocating it.
        let big = vec![7u8; 1000];
        assert!(
            request(
                server.address(),
                Limits::default(),
                &big,
                Duration::from_secs(2),
                10
            )
            .is_err()
        );
        // A request over the server's limit gets no echo.
        let huge = vec![1u8; 9000];
        assert!(
            request(
                server.address(),
                Limits::default(),
                &huge,
                Duration::from_secs(1),
                10_000
            )
            .is_err()
        );
        let path = match server.address() {
            Address::Socket(path) => Some(path.clone()),
            Address::Pipe(_) => None,
        };
        drop(server);
        if let Some(path) = path {
            assert!(!path.exists(), "socket file removed on drop");
        }
        Ok(())
    }

    #[test]
    fn a_slow_request_does_not_block_others() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let server = echo(dir.path(), "slow", 4)?;
        let address = server.address().clone();
        let slow = thread::spawn(move || {
            request(
                &address,
                Limits::default(),
                b"slow",
                Duration::from_secs(3),
                64,
            )
        });
        thread::sleep(Duration::from_millis(100));
        let start = Instant::now();
        assert_eq!(
            request(
                server.address(),
                Limits::default(),
                b"status",
                Duration::from_secs(2),
                64
            )?,
            b"status"
        );
        assert!(
            start.elapsed() < Duration::from_millis(500),
            "status waited {:?}",
            start.elapsed()
        );
        assert_eq!(slow.join().unwrap()?, b"slow");
        Ok(())
    }

    #[test]
    fn over_the_connection_limit_clients_get_busy() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let server = echo(dir.path(), "busy", 1)?;
        let address = server.address().clone();
        let first = thread::spawn(move || {
            request(
                &address,
                Limits::default(),
                b"slow",
                Duration::from_secs(3),
                64,
            )
        });
        thread::sleep(Duration::from_millis(150));
        assert_eq!(
            request(
                server.address(),
                Limits::default(),
                b"y",
                Duration::from_secs(2),
                64
            )?,
            b"busy"
        );
        assert_eq!(first.join().unwrap()?, b"slow");
        Ok(())
    }

    #[test]
    fn connecting_to_nothing_fails_fast() {
        let dir = tempfile::tempdir().unwrap();
        let start = Instant::now();
        assert!(connect(&address(dir.path(), "none"), Limits::default()).is_err());
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_silent_client_times_out_and_an_idle_one_stays_connected() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut server, listening) = Server::bind(address(dir.path(), "silent"))?;
        let (tx, rx) = std::sync::mpsc::channel();
        let limits = Limits {
            io_timeout: Duration::from_millis(200),
            ..Limits::default()
        };
        server.serve(
            listening,
            limits,
            4,
            move |mut connection| {
                let idle = (0..5).all(|_| matches!(connection.peer_closed(), Ok(false)));
                let _ = tx.send((idle, connection.read_frame().is_err()));
            },
            |_| {},
        )?;
        let _client = connect(server.address(), limits)?;
        let (idle, timed_out) = rx.recv_timeout(Duration::from_secs(2))?;
        assert!(idle, "an idle peer is not reported as closed");
        assert!(timed_out, "read gave up at its deadline");
        Ok(())
    }

    #[test]
    fn a_slow_reader_cannot_stretch_a_write_past_its_deadline() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut server, listening) = Server::bind(address(dir.path(), "slowread"))?;
        let (tx, rx) = std::sync::mpsc::channel();
        let limits = Limits {
            io_timeout: Duration::from_millis(200),
            ..Limits::default()
        };
        server.serve(
            listening,
            limits,
            4,
            move |mut connection| {
                let start = Instant::now();
                let result = connection.write_frame(&vec![0u8; 8 << 20]);
                let _ = tx.send((result.is_err(), start.elapsed()));
            },
            |_| {},
        )?;
        // Connect and never read.
        let _client = connect(server.address(), limits)?;
        let (failed, took) = rx.recv_timeout(Duration::from_secs(3))?;
        // Windows takes the whole frame into the pipe's buffers at once.
        assert_eq!(failed, cfg!(unix), "an unread 8 MiB frame");
        assert!(took < Duration::from_millis(600), "write took {took:?}");
        Ok(())
    }

    #[test]
    fn long_directories_fall_back_to_a_short_socket_path() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let deep = dir.path().join("x".repeat(120));
        std::fs::create_dir_all(&deep)?;
        let address = Address::for_process(&deep, "resident-1")?;
        if let Address::Socket(path) = &address {
            assert!(
                path.as_os_str().len() <= MAX_SOCKET_PATH,
                "{}",
                path.display()
            );
        }
        let (server, _listening) = Server::bind(address)?;
        drop(server);
        Ok(())
    }

    #[test]
    fn a_failed_bind_inside_async_code_is_an_error_not_a_panic() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let missing = Address::Socket(dir.path().join("missing").join("x.sock"));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let result = runtime.block_on(async move { Server::bind(missing).map(|_| ()) });
        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn requests_work_from_inside_an_async_runtime() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let server = echo(dir.path(), "nested", 4)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let reply = runtime.block_on(async {
            request(
                server.address(),
                Limits::default(),
                b"hi",
                Duration::from_secs(2),
                64,
            )
        })?;
        assert_eq!(reply, b"hi");
        // Dropping the server inside async code must not panic.
        runtime.block_on(async move { drop(server) });
        Ok(())
    }
}
