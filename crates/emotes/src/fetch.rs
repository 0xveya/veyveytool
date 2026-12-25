//! One request through curl, which downloads elsewhere in the app use too.
use anyhow::{Context, Result, anyhow, bail};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
};

/// Says what's asking, but not who or for whom.
const USER_AGENT: &str = "emote-picker/1.0";

/// curl's exit codes: the server answered with an error, and the file is
/// larger than it may be.
const HTTP_ERROR: i32 = 22;
const TOO_LARGE: i32 = 63;

fn command() -> Command {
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

/// What's at `url`, or its answer to `body`, if that's at most `limit` bytes.
/// Redirects aren't followed.
pub(crate) fn fetch(url: &str, body: Option<&[u8]>, limit: usize) -> Result<Vec<u8>> {
    let mut command = command();
    // None of the user's own options, and nothing unencrypted.
    command
        .args(["--disable", "--proto", "=https", "-sS", "--fail"])
        .args(["--connect-timeout", "10", "--max-time", "30"])
        .args(["--user-agent", USER_AGENT])
        .args(["--max-filesize", &limit.to_string()]);
    if body.is_some() {
        // On standard input, as other users can see a program's arguments.
        command.args(["--header", "Content-Type: application/json"]);
        command.args(["--data-binary", "@-"]);
    }
    run(command.args(["--", url]), body, limit)
}

fn run(command: &mut Command, body: Option<&[u8]>, limit: usize) -> Result<Vec<u8>> {
    let mut child = match command
        .stdin(if body.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            bail!("curl isn't installed (or not on PATH), and 7TV needs it")
        }
        Err(error) => return Err(error).context("Run curl"),
    };
    if let (Some(mut stdin), Some(body)) = (child.stdin.take(), body) {
        // If curl ended early, its exit code says why.
        let _ = stdin.write_all(body);
    }
    let mut answer = Vec::new();
    let stdout = child.stdout.take().context("curl has no output")?;
    // The size a server announces needn't be true.
    let read = stdout.take(limit as u64 + 1).read_to_end(&mut answer);
    if read.is_err() || answer.len() > limit {
        let _ = child.kill();
    }
    let out = child.wait_with_output().context("Run curl")?;
    read.context("Read from 7TV")?;
    if answer.len() > limit || out.status.code() == Some(TOO_LARGE) {
        bail!("7TV sent more than fits");
    }
    if !out.status.success() {
        let error = String::from_utf8_lossy(&out.stderr);
        if out.status.code() == Some(HTTP_ERROR) {
            if error.contains("429") {
                bail!("7TV wants fewer searches, try again in a minute");
            }
            bail!("7TV answered with an error: {}", error.trim());
        }
        return Err(anyhow!("{}", error.trim()).context("Can't reach 7TV"));
    }
    Ok(answer)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str, body: Option<&[u8]>, limit: usize) -> Result<Vec<u8>> {
        run(Command::new("sh").args(["-c", script]), body, limit)
    }

    #[test]
    fn an_answer_ends_at_its_limit() {
        assert_eq!(sh("cat", Some(b"12345"), 5).unwrap(), b"12345");
        // Without an end, so it has to be stopped.
        let error = sh("yes", None, 1000).unwrap_err();
        assert_eq!(error.to_string(), "7TV sent more than fits");
        let error = sh("exit 63", None, 1000).unwrap_err();
        assert_eq!(error.to_string(), "7TV sent more than fits");
    }

    #[test]
    fn a_failure_says_what_failed() {
        let error = |script| format!("{:#}", sh(script, None, 9).unwrap_err());
        assert_eq!(
            error("echo no network >&2; exit 6"),
            "Can't reach 7TV: no network"
        );
        assert_eq!(
            error("echo 429 >&2; exit 22"),
            "7TV wants fewer searches, try again in a minute"
        );
    }
}
