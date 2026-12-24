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
            child.kill()?;
            child.wait()?;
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn run(script: &str, cancel: bool) -> Result<Output> {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        output_within(command, Duration::from_secs(1), &AtomicBool::new(cancel))
    }

    #[test]
    fn both_outputs_and_the_status_come_back() {
        let output = run("echo out; echo err >&2; exit 3", false).unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert_eq!(
            (&*output.stdout, &*output.stderr),
            (&b"out\n"[..], &b"err\n"[..])
        );
    }

    #[test]
    fn a_program_that_hangs_is_stopped() {
        let started = Instant::now();
        assert!(run("exec sleep 5", false).is_err());
        assert_eq!(
            run("exec sleep 5", true).unwrap_err().to_string(),
            "Cancelled"
        );
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
