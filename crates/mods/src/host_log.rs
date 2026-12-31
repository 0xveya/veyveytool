//! What the mod host said about its own start, read from its log.

use std::fs::File;
use std::io::Read;
use std::path::Path;

/// The lines about a start are among the first ones.
const MAX_READ: u64 = 512 * 1024;

/// How far the mod host inside the game got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostState {
    /// Nothing said yet.
    Starting,
    /// It gave up, and the game was closed before it ran.
    Failed(String),
    /// The game runs with mods.
    Ready {
        /// File names of DLLs that didn't load.
        failed_dlls: Vec<String>,
        /// Whether every DLL had its turn.
        done: bool,
    },
}

/// The state of the host that writes to `log`. [`prepare_managed_launch`]
/// removes the log of the start before.
///
/// [`prepare_managed_launch`]: crate::prepare_managed_launch
pub fn host_state(log: &Path) -> HostState {
    let mut bytes = Vec::new();
    if let Ok(file) = File::open(log) {
        let _ = file.take(MAX_READ).read_to_end(&mut bytes);
    }
    parse(&String::from_utf8_lossy(&bytes))
}

fn parse(log: &str) -> HostState {
    let mut ready = false;
    let mut done = true;
    let mut failed_dlls = Vec::new();
    for line in log.lines() {
        if let Some(error) = line.strip_prefix("[error] ") {
            return HostState::Failed(error.to_owned());
        } else if let Some(rest) = line.strip_prefix("[init] ") {
            ready |= rest == "ready";
            if let Some((_, dlls)) = rest.split_once(" dlls=") {
                done = dlls.starts_with("0 ");
            }
        } else if line == "[dll] done" {
            done = true;
        } else if let Some(rest) = line.strip_prefix("[dll] failed to load ")
            && !rest.contains("optional=true")
        {
            let path = rest.rsplit_once(" (err ").map_or(rest, |(path, _)| path);
            let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
            failed_dlls.push(name.to_owned());
        }
    }
    if ready {
        HostState::Ready { failed_dlls, done }
    } else {
        HostState::Starting
    }
}

/// One line about DLLs that didn't load, if there are any.
pub fn failed_dlls_text(failed: &[String]) -> Option<String> {
    match failed {
        [] => None,
        [one] => Some(format!("{one} didn't load, the game runs without it")),
        many => Some(format!(
            "{} didn't load, the game runs without them",
            many.join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_a_start_through_the_log() {
        let init = "[init] game=elden-ring vfs_enabled=true mapped_files=6 dlls=2 save_override=x";
        assert_eq!(parse(""), HostState::Starting);
        assert_eq!(parse(init), HostState::Starting);
        let mut log = format!("{init}\n[fs] hooked CreateFileW\n[init] ready\n");
        let ready = |failed: &[&str], done| HostState::Ready {
            failed_dlls: failed.iter().map(|&s| s.to_owned()).collect(),
            done,
        };
        assert_eq!(parse(&log), ready(&[], false));
        log += "[dll] failed to load Z:\\mods (1)\\Broken\\broken.dll (err 193, optional=false)\n";
        log += "[dll] failed to load Z:\\mods\\extra.dll (err 126, optional=true)\n";
        assert_eq!(parse(&log), ready(&["broken.dll"], false));
        log += "[dll] loaded Z:\\mods\\hello.dll\n[dll] done\n";
        assert_eq!(parse(&log), ready(&["broken.dll"], true));

        let files_only = "[init] game=x mapped_files=1 dlls=0 save_override=none\n[init] ready\n";
        assert_eq!(parse(files_only), ready(&[], true));
    }

    #[test]
    fn a_host_that_gave_up_says_why() {
        let log = "[init] game=x dlls=0 save_override=none\n[error] init failed: no CreateFileW\n";
        assert_eq!(
            parse(log),
            HostState::Failed("init failed: no CreateFileW".into())
        );
    }
}
