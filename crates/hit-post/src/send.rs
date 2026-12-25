use crate::Post;
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::{Arc, Mutex, PoisonError, mpsc},
};

/// Hits waiting for an address that doesn't answer. More than that are left
/// out, so that they don't pile up for hours.
const WAITING: usize = 64;

/// Whether something can be sent to this address.
pub fn check(address: &str) -> Result<()> {
    let rest = (address.strip_prefix("https://")).or_else(|| address.strip_prefix("http://"));
    let is_whole = rest.is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'));
    ensure!(
        is_whole,
        "Use an address that starts with https:// or http://"
    );
    ensure!(
        !address.contains(|letter: char| letter.is_whitespace() || letter.is_control()),
        "An address has no spaces"
    );
    Ok(())
}

/// Sends one after the other on its own thread, which ends when this is
/// dropped and everything is sent.
pub struct Sender {
    queue: mpsc::SyncSender<(String, Post)>,
    problem: Arc<Mutex<Option<String>>>,
}

impl Sender {
    pub fn start() -> Result<Self> {
        let (queue, posts) = mpsc::sync_channel::<(String, Post)>(WAITING);
        let problem = Arc::new(Mutex::new(None));
        let told = problem.clone();
        std::thread::Builder::new()
            .name("hit-post".to_owned())
            .spawn(move || {
                for (address, post) in posts {
                    if let Err(error) = send(&address, &post) {
                        let mut told = told.lock().unwrap_or_else(PoisonError::into_inner);
                        *told = Some(format!("{error:#}"));
                    }
                }
            })?;
        Ok(Self { queue, problem })
    }

    pub fn send(&self, address: &str, post: Post) {
        // A full queue means the address is down, which was told already.
        let _ = self.queue.try_send((address.to_owned(), post));
    }

    /// Why the last hits didn't arrive, said once.
    pub fn problem(&self) -> Option<String> {
        let mut problem = (self.problem.lock()).unwrap_or_else(PoisonError::into_inner);
        problem.take()
    }
}

fn curl() -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW` from the Win32 process creation flags.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn send(address: &str, post: &Post) -> Result<()> {
    check(address)?;
    let body = serde_json::to_vec(post)?;
    let mut child = curl()
        // None of the user's own options, which could write logs, and no
        // other kind of address.
        .args(["--disable", "--globoff", "--proto", "=http,https"])
        .args(["--fail", "--silent", "--show-error"])
        .args(["--connect-timeout", "5", "--max-time", "10"])
        .args(["--header", "Content-Type: application/json"])
        .args(["--data-binary", "@-", "--", address])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("Start curl")?;
    // If it ended before it read this, what it says tells more.
    let written = (child.stdin.take()).map_or(Ok(()), |mut stdin| stdin.write_all(&body));
    let output = child.wait_with_output()?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said.lines().next().unwrap_or("curl failed");
        // It starts with a number for programs, like `curl: (7)`.
        bail!("{}", said.split_once(") ").map_or(said, |(_, said)| said));
    }
    Ok(written?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read},
        net::TcpListener,
        time::{Duration, Instant},
    };

    fn post() -> Post {
        Post {
            user_id: "vey".into(),
            game_name: "Elden Ring".into(),
            game_profile: "Story".into(),
            split_name: "Margit \"the Fell\"".into(),
            split_hits: 1,
            total_hits: 2,
            timestamp: String::new(),
            attempt_count: 3,
            split_best: 0,
            total_best: 0,
            igt_milliseconds: 0,
            igt_formatted: String::new(),
        }
    }

    #[test]
    fn addresses_are_checked() {
        for good in ["https://a.b/c?d=[1]", "http://localhost:8080"] {
            assert!(check(good).is_ok(), "{good}");
        }
        for bad in ["", "a.b", "file:///etc/passwd", "https://", "https://a b"] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_hit_arrives_whole() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/hits", server.local_addr().unwrap());
        let sender = Sender::start().unwrap();
        sender.send(&address, post());
        let (stream, _) = server.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let (mut head, mut length) = (String::new(), 0);
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            let line = line.to_lowercase();
            if let Some(size) = line.strip_prefix("content-length:") {
                length = size.trim().parse().unwrap();
            }
            head.push_str(&line);
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        assert!(head.starts_with("post /hits http"), "{head}");
        assert!(head.contains("content-type: application/json"), "{head}");
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["SplitName"], "Margit \"the Fell\"");

        (&stream)
            .write_all(b"HTTP/1.1 500 Oh\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        let started = Instant::now();
        let problem = loop {
            if let Some(problem) = sender.problem() {
                break problem;
            }
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(problem.contains("500"), "{problem}");
        assert_eq!(sender.problem(), None, "said once");
    }
}
