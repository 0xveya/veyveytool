//! Running another program without waiting for it forever.
use crate::fs::retry_io;
use anyhow::{Context, Result, bail};
use std::fs::File;
use std::io::{Read, Seek};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The most of an output that is read.
const LONGEST_OUTPUT: u64 = 1 << 20;

/// What `command` says until it ends. Stops it after `longest`, or once
/// `cancel` is set. It writes to files, as something it started may run on and
/// would keep a pipe open.
pub fn output_within(
    mut command: Command,
    longest: Duration,
    cancel: &AtomicBool,
) -> Result<Output> {
    let started = Instant::now();
    let (stdout, stderr) = (tempfile::tempfile()?, tempfile::tempfile()?);
    command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    let mut child = retry_io(|| command.spawn()).context("It doesn't start")?;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let cancelled = cancel.load(Ordering::Relaxed);
        if cancelled || started.elapsed() > longest {
            // It can't be stopped when it is just ending. Waiting for one that
            // goes on would never end.
            if child.kill().is_ok() {
                child.wait()?;
            }
            if cancelled {
                bail!("Cancelled");
            }
            bail!("It takes longer than {} seconds", longest.as_secs());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Ok(Output {
        status,
        stdout: read(stdout)?,
        stderr: read(stderr)?,
    })
}

fn read(mut file: File) -> Result<Vec<u8>> {
    file.rewind()?;
    let mut bytes = Vec::new();
    file.take(LONGEST_OUTPUT).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HANG: &str = if cfg!(windows) {
        "ping -n 6 127.0.0.1"
    } else {
        "exec sleep 5"
    };

    fn run(script: &str, cancel: bool) -> Result<Output> {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.arg("/C");
            command
        } else {
            let mut command = Command::new("sh");
            command.arg("-c");
            command
        };
        command.arg(script);
        output_within(command, Duration::from_secs(1), &AtomicBool::new(cancel))
    }

    #[test]
    fn both_outputs_and_the_status_come_back() {
        let output = run("echo out&& echo err>&2&& exit 3", false).unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(output.stdout.trim_ascii(), b"out");
        assert_eq!(output.stderr.trim_ascii(), b"err");
    }

    #[test]
    fn a_program_that_hangs_is_stopped() {
        let started = Instant::now();
        assert!(run(HANG, false).is_err());
        let error = run(HANG, true).unwrap_err();
        assert_eq!(error.to_string(), "Cancelled");
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
