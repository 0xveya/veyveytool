use crate::build::check_with;
use crate::diagnostics::{test_dir_lifecycle, test_install_swap};
use crate::fs::{choose_cache_dir_from, remove_dir_force};
use crate::git::git;
use crate::*;
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use veyveytool_programs::quiet;

#[test]
fn explains_build_and_os_failures() {
    for (text, needle) in [
        ("error: linker `link.exe` not found", "Build Tools"),
        ("error: linker `cc` not found", "C compiler"),
        ("No space left on device (os error 28)", "disk is full"),
        (
            "The process cannot access the file because it is being used by another process. (os error 32)",
            "in use",
        ),
        ("Access is denied. (os error 5)", "denied access"),
        (
            "error: rustup could not choose a version of cargo to run",
            "rustup default stable",
        ),
    ] {
        let help = explain(text).unwrap_or_else(|| panic!("no help for {text:?}"));
        assert!(help.contains(needle), "{text:?} -> {help}");
    }
    assert!(explain("error[E0308]: mismatched types").is_none());
}

#[test]
fn install_replaces_the_previous_backup() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("veyveytool");
    let built = dir.path().join("built");
    std::fs::write(&exe, b"old").unwrap();
    std::fs::write(&built, b"new").unwrap();
    install(
        &built,
        &exe,
        &InstallLock::take(&lock_folder(), &exe).unwrap(),
    )
    .unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"new");
    assert_eq!(std::fs::read(exe.with_extension("old")).unwrap(), b"old");
    // Again: the previous backup is replaced, no staging file is left.
    std::fs::write(&built, b"newer").unwrap();
    install(
        &built,
        &exe,
        &InstallLock::take(&lock_folder(), &exe).unwrap(),
    )
    .unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"newer");
    assert_eq!(std::fs::read(exe.with_extension("old")).unwrap(), b"new");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn a_backup_keeps_every_dot_of_the_name() {
    let name = |of: &str| {
        let backup = crate::build::backup_of(Path::new(of));
        backup.to_str().unwrap().to_owned()
    };
    assert_eq!(name("veyveytool"), "veyveytool.old");
    assert_eq!(name("veyveytool.exe"), "veyveytool.old");
    assert_eq!(
        name("veyveytool-0.5.3-linux-x86_64"),
        "veyveytool-0.5.3-linux-x86_64.old"
    );
}

fn run_git(dir: &Path, args: &[&str]) {
    let status = quiet("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[test]
fn check_lists_new_commits_from_a_remote() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let remote = temp.path().join("remote");
    std::fs::create_dir(&remote)?;
    run_git(&remote, &["init", "-q", "-b", "master"]);
    run_git(&remote, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let first = git(Some(&remote), &["rev-parse", "HEAD"])?;
    run_git(&remote, &["commit", "-q", "--allow-empty", "-m", "second"]);
    run_git(&remote, &["commit", "-q", "--allow-empty", "-m", "third"]);
    let head = git(Some(&remote), &["rev-parse", "HEAD"])?;
    let provenance = Provenance {
        kind: "source".into(),
        version: "0.1.0".into(),
        commit: first.clone(),
        dirty: false,
        remote: remote.to_string_lossy().into_owned(),
        branch: "master".into(),
        source: PathBuf::new(),
    };
    // Quick probe: just the head.
    assert_eq!(
        check(&provenance, false)?,
        Status::Available {
            commit: head.clone(),
            changes: Vec::new(),
            version: None,
            changelog: None,
        }
    );
    let up_to_date = Provenance {
        commit: head.clone(),
        ..provenance.clone()
    };
    assert_eq!(check(&up_to_date, false)?, Status::UpToDate);
    // With history: the commits after the installed one, newest first.
    let cache = temp.path().join("cache");
    match check_with(&provenance, true, &cache)? {
        Status::Available {
            commit, changes, ..
        } => {
            assert_eq!(commit, head);
            let subjects: Vec<_> = changes.iter().map(|c| c.subject.as_str()).collect();
            assert_eq!(subjects, ["third", "second"]);
        }
        other => panic!("{other:?}"),
    }
    // A commit the remote doesn't have (local work) is reported, not guessed.
    let local = Provenance {
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
        ..provenance.clone()
    };
    assert!(matches!(
        check_with(&local, true, &cache)?,
        Status::Diverged { .. }
    ));
    assert!(unsupported(&Provenance::default()).is_some());
    // Option-looking remotes and Cargo's git cache are refused, never run.
    for remote in [
        "--upload-pack=touch /tmp/pwned",
        "file:///home/u/.cargo/git/db/x",
    ] {
        let bad = Provenance {
            remote: remote.into(),
            ..provenance.clone()
        };
        assert!(unsupported(&bad).is_some(), "{remote}");
        assert!(check(&bad, false).is_err());
    }
    assert!(remote_head("--upload-pack=x", "master").is_err());
    assert!(remote_head(&provenance.remote, "missing").is_err());
    Ok(())
}

#[test]
fn install_swaps_and_keeps_a_backup() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let exe = temp.path().join("veyveytool");
    let built = temp.path().join("built");
    std::fs::write(&exe, b"old")?;
    std::fs::write(&built, b"new")?;
    let lock = InstallLock::take(&lock_folder(), &exe)?;
    install(&built, &exe, &lock)?;
    assert_eq!(std::fs::read(&exe)?, b"new");
    assert_eq!(std::fs::read(exe.with_extension("old"))?, b"old");
    // Never "install" over a backup (what current_exe() names after another
    // instance updated the binary).
    assert!(install(&built, &exe.with_extension("old"), &lock).is_err());
    assert_eq!(std::fs::read(exe.with_extension("old"))?, b"old");
    Ok(())
}

#[test]
fn changelog_sections_newer_than_the_installed_version() {
    let log = "# Changelog\n\nintro\n\n## 0.1.3 — c\n- three\n\n## 0.1.2 — b\n- two\n\n## 0.1.1 — a\n- one\n";
    assert_eq!(
        changes_since(log, "0.1.1").unwrap(),
        "## 0.1.3 — c\n- three\n\n## 0.1.2 — b\n- two"
    );
    assert_eq!(
        changes_since(log, "0.0.9").unwrap(),
        "## 0.1.3 — c\n- three"
    );
}

#[test]
fn package_version_reads_the_package_table() {
    let manifest = "[workspace]\nversion = \"9\"\n[package]\nname = \"veyveytool\"\nversion = \"0.1.2\"\n[dependencies]\nx = { version = \"1\" }";
    assert_eq!(package_version(manifest).as_deref(), Some("0.1.2"));
    assert_eq!(package_version("[dependencies]\nversion = \"1\""), None);
}

#[test]
fn git_failures_get_plain_explanations() {
    assert!(
        explain("git@github.com: Permission denied (publickey).")
            .unwrap()
            .contains("SSH key")
    );
    assert!(
        explain("Host key verification failed.")
            .unwrap()
            .contains("known_hosts")
    );
    assert!(
        explain("ERROR: Repository not found.")
            .unwrap()
            .contains("no access")
    );
    assert!(
        explain("ssh: Could not resolve hostname github.com")
            .unwrap()
            .contains("network")
    );
    assert!(
        explain(
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
        )
        .unwrap()
        .contains("credential helper")
    );
    assert!(
        explain("fatal: detected dubious ownership in repository at 'C:/foo'")
            .unwrap()
            .contains("another Windows account")
    );
    assert!(explain("something else").is_none());
}

#[test]
fn remove_dir_force_clears_readonly_git_packfiles() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path().join("update-source");
    let pack = repo.join(".git").join("objects").join("pack");
    std::fs::create_dir_all(&pack)?;
    let idx = pack.join("pack-1234.idx");
    std::fs::write(&idx, b"packdata")?;
    let mut perms = std::fs::metadata(&idx)?.permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&idx, perms)?;

    remove_dir_force(&repo)?;
    assert!(!repo.exists());
    Ok(())
}

#[test]
fn sanitize_remote_strips_embedded_credentials() {
    assert_eq!(
        sanitize_remote("https://user:ghp_secret@github.com/0xveya/veyveytool.git"),
        "https://***@github.com/0xveya/veyveytool.git"
    );
    assert_eq!(
        sanitize_remote("https://ghp_token@github.com/0xveya/veyveytool.git"),
        "https://***@github.com/0xveya/veyveytool.git"
    );
    assert_eq!(
        sanitize_remote("git@github.com:0xveya/veyveytool.git"),
        "git@github.com:0xveya/veyveytool.git"
    );
    assert_eq!(
        sanitize_remote("https://github.com/0xveya/veyveytool.git"),
        "https://github.com/0xveya/veyveytool.git"
    );
}

#[test]
fn choose_cache_dir_skips_unwritable_parent_and_falls_back() -> Result<()> {
    let temp = tempfile::tempdir()?;
    // Use a regular file as a fake parent so create_dir_all / probe fails
    // reliably even when tests run as root.
    let blocked_parent = temp.path().join("not-a-dir");
    std::fs::write(&blocked_parent, b"blocker")?;
    let bad = blocked_parent.join("update-source");
    let good = temp.path().join("good").join("update-source");
    let chosen = choose_cache_dir_from(&[bad, good.clone()])?;
    assert_eq!(chosen, good);
    // What is in a folder stays, whoever it belongs to.
    std::fs::create_dir_all(&good)?;
    std::fs::write(good.join("mine"), "")?;
    choose_cache_dir_from(std::slice::from_ref(&good))?;
    assert!(good.join("mine").exists());
    Ok(())
}

#[test]
fn diagnostics_report_includes_context_and_redacts_tokens() {
    let p = Provenance {
        kind: "source".into(),
        version: "0.2.29".into(),
        commit: "abcdef1234567890".into(),
        dirty: false,
        remote: "https://ghp_supersecret@github.com/0xveya/veyveytool.git".into(),
        branch: "master".into(),
        source: PathBuf::new(),
    };
    // What git says about the same remote, and a signed link.
    let failed = remote_head("https://ghp_supersecret@localhost:1/x.git", "master");
    let error = format!(
        "Access is denied (os error 5)\n{:#}\n'https://cdn/x?sig=ghp_supersecret'",
        failed.unwrap_err()
    );
    let report = diagnostics(&p, "Fetching", None, &error);
    assert!(report.contains("'https://cdn/x?***'"));
    assert!(report.contains("0.2.29"));
    assert!(report.contains("abcdef1"));
    assert!(report.contains("failed step: Fetching"));
    assert!(report.contains("Access is denied (os error 5)"));
    assert!(report.contains("https://***@github.com/0xveya/veyveytool.git"));
    assert!(!report.contains("ghp_supersecret"));
}

#[test]
fn self_test_creates_and_removes_dirs_cleanly() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let exe = temp.path().join("veyveytool");
    std::fs::write(&exe, b"real-binary")?;
    let dir_msg = test_dir_lifecycle(temp.path(), "unit")?;
    assert!(dir_msg.contains("read-only cleanup OK"));
    let swap_msg = test_install_swap(temp.path())?;
    assert!(swap_msg.contains("cleanup OK"));
    // Real binary untouched and no stray `.vt-selftest-*` files left behind.
    assert_eq!(std::fs::read(&exe)?, b"real-binary");
    let leftovers: Vec<_> = std::fs::read_dir(temp.path())?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains("selftest"))
        .collect();
    assert!(leftovers.is_empty(), "leftovers: {leftovers:?}");
    Ok(())
}

#[test]
fn config_round_trips_windows_paths_and_modes() -> Result<()> {
    use crate::config::{load_config_from, save_config_to};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("update.toml");
    let cfg = UpdateConfig {
        mode: UpdateMode::Binary,
        auto_update: true,
        repo_dir: Some(PathBuf::from(r"C:\Users\friend\dev\veyveytool")),
        binary_path: Some(r"\\nas\builds\veyveytool.exe".into()),
    };
    save_config_to(&path, &cfg)?;
    assert_eq!(load_config_from(&path, UpdateConfig::default())?, cfg);

    // A published binary keeps its own default until a mode is chosen.
    let release = UpdateConfig {
        mode: UpdateMode::Release,
        ..UpdateConfig::default()
    };
    let missing = temp.path().join("missing.toml");
    assert_eq!(load_config_from(&missing, release.clone())?, release);
    std::fs::write(&path, "auto_update = true # at night\n")?;
    let loaded = load_config_from(&path, release)?;
    assert_eq!(
        (loaded.mode, loaded.auto_update),
        (UpdateMode::Release, true)
    );
    Ok(())
}

#[test]
fn a_broken_config_is_reported_and_kept() -> Result<()> {
    use crate::config::{load_config_from, save_config_to};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("update.toml");
    for text in ["mode = \"nightly\"\n", "auto_update = yes\n"] {
        std::fs::write(&path, text)?;
        assert!(load_config_from(&path, UpdateConfig::default()).is_err());
        save_config_to(&path, &UpdateConfig::default())?;
        assert_eq!(
            std::fs::read_to_string(path.with_extension("toml.invalid"))?,
            text
        );
        assert!(load_config_from(&path, UpdateConfig::default()).is_ok());
    }
    Ok(())
}

#[test]
fn updates_over_plain_http_need_a_person() {
    let config = |path: &str| UpdateConfig {
        mode: UpdateMode::Binary,
        binary_path: Some(path.into()),
        ..Default::default()
    };
    assert!(config("http://nas/veyveytool").no_auto_update().is_some());
    for path in ["https://nas/veyveytool", "/mnt/nas/veyveytool"] {
        assert!(config(path).no_auto_update().is_none(), "{path}");
    }
}

#[test]
fn an_update_in_a_checkout_leaves_the_checkout_alone() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path().join("repo");
    std::fs::create_dir(&repo)?;
    run_git(&repo, &["init", "-q", "-b", "work"]);
    run_git(&repo, &["remote", "add", "origin", "git@example.com:mine"]);
    std::fs::write(repo.join("file"), "first")?;
    run_git(&repo, &["add", "file"]);
    run_git(&repo, &["commit", "-q", "-m", "first"]);
    let first = git(Some(&repo), &["rev-parse", "HEAD"])?;
    std::fs::write(repo.join("file"), "second")?;
    run_git(&repo, &["commit", "-q", "-a", "-m", "second"]);
    let second = git(Some(&repo), &["rev-parse", "HEAD"])?;
    std::fs::write(repo.join("file"), "not committed")?;

    let remote = repo.to_str().unwrap();
    assert_eq!(
        crate::git::sync_clone(&repo, remote, "work", false)?,
        second
    );
    for (commit, text) in [(&first, "first"), (&second, "second")] {
        let source = crate::build::worktree(&repo, commit)?;
        assert_eq!(std::fs::read_to_string(source.join("file"))?, text);
    }
    assert_eq!(std::fs::read_to_string(repo.join("file"))?, "not committed");
    assert_eq!(git(Some(&repo), &["branch", "--show-current"])?, "work");
    assert_eq!(
        git(Some(&repo), &["remote", "get-url", "origin"])?,
        "git@example.com:mine"
    );
    Ok(())
}

#[test]
fn a_failing_git_is_not_an_unknown_commit() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let missing = "0123456789abcdef0123456789abcdef01234567";
    assert!(crate::git::is_ancestor(temp.path(), missing, missing).is_err());
    run_git(temp.path(), &["init", "-q", "-b", "master"]);
    assert!(!crate::git::is_ancestor(temp.path(), missing, missing)?);
    Ok(())
}

#[test]
fn build_folders_in_use_survive_other_updates() -> Result<()> {
    use crate::fs::TempTarget;
    let temp = tempfile::tempdir()?;
    let root = || std::iter::once(temp.path().to_owned());
    let running = TempTarget::in_first(root())?;
    let abandoned = temp.path().join("vt-update-crashed");
    let foreign = temp.path().join("vt-update-of-something-else");
    for folder in [&abandoned, &foreign] {
        std::fs::create_dir(folder)?;
    }
    std::fs::write(abandoned.join(".in-use"), "")?;

    let other = TempTarget::in_first(root())?;
    assert!(running.path().is_dir() && foreign.is_dir());
    assert!(!abandoned.exists());
    let path = other.path().to_owned();
    drop(other);
    assert!(!path.exists() && running.path().is_dir());
    Ok(())
}

#[test]
fn a_package_managers_binary_is_left_to_it() {
    for mode in [UpdateMode::Source, UpdateMode::Binary, UpdateMode::Release] {
        let config = UpdateConfig {
            mode,
            ..Default::default()
        };
        let path = Path::new("/usr/bin/veyveytool");
        let update = update_if_changed(&Provenance::default(), &config, "x", path, &mut |_| {});
        assert!(update.unwrap_err().to_string().contains("package manager"));
    }
}

#[test]
fn only_a_program_is_one() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let page = temp.path().join("page");
    std::fs::write(&page, "<!doctype html>")?;
    assert!(!crate::binary::is_program(&page)?);
    assert!(crate::binary::is_program(&std::env::current_exe()?)?);
    Ok(())
}

/// Something that knows `--version` like veyveytool does, and its name.
const PROGRAM: &str = env!("CARGO");
const NAME: &str = "cargo";

#[test]
fn a_binary_that_does_not_start_replaces_nothing() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let exe = temp.path().join("installed");
    std::fs::write(&exe, "old")?;
    let source = temp.path().join("source");
    let program = std::fs::read(PROGRAM)?;
    // Another file, and a program that is still being copied.
    for content in [b"new-binary-v2", &program[..program.len() / 50]] {
        std::fs::write(&source, content)?;
        let source = source.to_str().unwrap();
        assert!(crate::binary::update_binary(source, &exe, NAME, &mut |_| {}).is_err());
        assert_eq!(std::fs::read(&exe)?, b"old");
        assert_eq!(std::fs::read_dir(temp.path())?.count(), 2);
    }
    Ok(())
}

#[test]
fn another_program_replaces_nothing() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let exe = temp.path().join("installed");
    std::fs::write(&exe, "old")?;
    let update = |name| crate::binary::update_binary(PROGRAM, &exe, name, &mut |_| {});
    let error = update(crate::binary::PROGRAM).unwrap_err();
    assert!(error.to_string().contains("another program"), "{error}");
    assert_eq!(std::fs::read(&exe)?, b"old");
    update(NAME)?;
    assert_ne!(std::fs::read(&exe)?, b"old");
    Ok(())
}

#[test]
fn a_new_build_takes_updates_from_where_it_came_from() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let write = |file: &str, text: &str| std::fs::write(temp.path().join(file), text);
    let package = "name = \"veyveytool\"\nversion = \"0.1.0\"\n";
    write(
        "Cargo.toml",
        &format!("[package]\n{package}edition = \"2024\"\n[workspace]\n"),
    )?;
    write(
        "Cargo.lock",
        &format!("version = 4\n[[package]]\n{package}"),
    )?;
    std::fs::create_dir(temp.path().join("src"))?;
    write(
        "src/main.rs",
        "fn main() { print!(\"{} {}\", env!(\"VEYVEYTOOL_UPDATE_REMOTE\"), env!(\"VEYVEYTOOL_UPDATE_BRANCH\")) }",
    )?;
    let provenance = Provenance {
        remote: "https://example.com/upstream".into(),
        branch: "stable".into(),
        ..Default::default()
    };
    let target = temp.path().join("target");
    let built = crate::build::build(temp.path(), &target, &provenance, &mut |_| {})?;
    let output = std::process::Command::new(built).output()?;
    assert_eq!(output.stdout, b"https://example.com/upstream stable");
    Ok(())
}

#[test]
fn binary_mode_checks_and_installs_from_file_or_folder() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let install_dir = temp.path().join("installed");
    let drop_dir = temp.path().join("drop");
    std::fs::create_dir_all(&install_dir)?;
    std::fs::create_dir_all(&drop_dir)?;

    let exe = install_dir.join(crate::binary::binary_filename());
    let src_bin = drop_dir.join(crate::binary::binary_filename());
    std::fs::write(&exe, b"old-binary-v1")?;
    std::fs::copy(PROGRAM, &src_bin)?;

    let cfg = UpdateConfig {
        mode: UpdateMode::Binary,
        binary_path: Some(drop_dir.to_string_lossy().into_owned()),
        ..Default::default()
    };
    // Works even for a release build without git provenance!
    let prov = Provenance {
        kind: "release".into(),
        ..Default::default()
    };
    assert!(unsupported_for(&prov, &cfg).is_none());
    let status = check_with_config(&prov, &cfg, Some(&exe), true)?;
    assert!(matches!(status, Status::Available { .. }));

    let mut steps = Vec::new();
    let source = drop_dir.to_str().unwrap();
    let installed = crate::binary::update_binary(source, &exe, NAME, &mut |s| {
        steps.push(format!("{s:?}"));
    })?;
    assert_eq!(installed.as_ref(), Some(&exe));
    assert!(crate::binary::files_identical(&exe, &src_bin)?);
    assert_eq!(std::fs::read(exe.with_extension("old"))?, b"old-binary-v1");

    // Now identical -> UpToDate!
    assert_eq!(
        check_with_config(&prov, &cfg, Some(&exe), true)?,
        Status::UpToDate
    );

    // Self-test in Binary mode passes and leaves no leftovers.
    let report = self_test_with_config(&prov, &cfg, Some(&exe));
    assert!(report.ok, "binary self-test failed: {:?}", report.checks);
    Ok(())
}

#[test]
fn configured_repo_dir_self_test_checks_incremental_target_without_deleting() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path().join("my-repo");
    let target = repo.join("target");
    std::fs::create_dir_all(&target)?;
    run_git(&repo, &["init", "-q", "-b", "master"]);
    run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    // Simulate an existing Cargo incremental artifact inside `target/`.
    std::fs::write(target.join(".fingerprint-sentinel"), b"keep-me")?;
    // Ignore target/ so repo is clean.
    std::fs::write(repo.join(".gitignore"), "target/\n")?;
    run_git(&repo, &["add", ".gitignore"]);
    run_git(&repo, &["commit", "-q", "-m", "ignore target"]);

    let cfg = UpdateConfig {
        mode: UpdateMode::Source,
        repo_dir: Some(repo.clone()),
        ..Default::default()
    };
    let report = self_test_with_config(&Provenance::default(), &cfg, None);
    assert!(
        report
            .checks
            .iter()
            .any(|c| c.name == "Configured repo folder" && c.ok),
        "{:?}",
        report.checks
    );
    assert!(
        report
            .checks
            .iter()
            .any(|c| c.name == "Incremental build folder" && c.ok),
        "{:?}",
        report.checks
    );
    // Sentinel inside target/ must still exist!
    assert_eq!(
        std::fs::read(target.join(".fingerprint-sentinel"))?,
        b"keep-me"
    );
    Ok(())
}

/// Name and result of every check that is not about this machine's tools.
fn folder_checks(report: &SelfTestReport) -> Vec<(&str, bool, &str)> {
    report
        .checks
        .iter()
        .filter(|c| !matches!(c.name.as_str(), "Git" | "Cargo"))
        .map(|c| (c.name.as_str(), c.ok, c.detail.as_str()))
        .collect()
}

#[test]
fn self_test_says_when_no_binary_source_is_configured() {
    let temp = tempfile::tempdir().unwrap();
    let cfg = UpdateConfig {
        mode: UpdateMode::Binary,
        ..Default::default()
    };
    let exe = temp.path().join("veyveytool");
    let report = self_test_with_config(&Provenance::default(), &cfg, Some(&exe));
    assert!(!report.ok);
    let checks = folder_checks(&report);
    assert_eq!(
        checks[0],
        (
            "Binary source",
            false,
            "No binary file, folder, or URL configured"
        )
    );
    assert_eq!(checks[1].0, "Install folder permissions");
    assert!(checks[1].1, "{checks:?}");
    assert!(
        report
            .diagnostics
            .contains("failed step: SelfTest (failed)")
    );
    assert!(report.diagnostics.contains(
        "[FAIL] Binary source: No binary file, folder, or URL configured\n[OK] Install folder"
    ));
}

#[test]
fn self_test_fails_an_executable_without_a_folder() {
    let cfg = UpdateConfig {
        mode: UpdateMode::Binary,
        ..Default::default()
    };
    let report = self_test_with_config(&Provenance::default(), &cfg, Some(Path::new("/")));
    let checks = folder_checks(&report);
    assert_eq!(
        checks[1],
        (
            "Install folder permissions",
            false,
            "/ has no parent folder"
        )
    );
}

#[test]
fn self_test_tells_a_checkout_from_a_missing_one() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path().join("repo");
    let cfg = UpdateConfig {
        repo_dir: Some(repo.clone()),
        ..Default::default()
    };
    let exe = temp.path().join("veyveytool");
    let run = || self_test_with_config(&Provenance::default(), &cfg, Some(&exe));

    let report = run();
    let names: Vec<_> = report.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Configured repo folder",
            "Incremental build folder",
            "Install folder permissions",
            "Git",
            "Cargo",
            "Remote access"
        ]
    );
    let checks = folder_checks(&report);
    assert!(
        checks[0]
            .2
            .ends_with("repo (parent writable, will clone on update)")
    );
    assert!(checks[3].1 && checks[3].2.starts_with("skipped ("));
    assert!(!repo.exists(), "the test must not create the checkout");

    std::fs::create_dir(&repo)?;
    assert!(folder_checks(&run())[0].2.ends_with("repo (writable)"));

    run_git(&repo, &["init", "-q", "-b", "master"]);
    std::fs::write(repo.join("new.txt"), b"mine")?;
    let report = run();
    let checks = folder_checks(&report);
    // Updates build in a worktree, so changes are in nobody's way.
    assert!(checks[0].1 && checks[0].2.ends_with("(git checkout, writable)"));
    assert_eq!(std::fs::read(repo.join("new.txt"))?, b"mine");
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_program_that_leaves_another_behind_still_answers() {
    let ask = |script: &str| {
        let mut command = quiet("sh");
        command.args(["-c", script]);
        crate::binary::ask(command, "it", std::time::Duration::from_secs(1))
    };
    let (status, answer) = ask("sleep 3 & echo tool 1").unwrap();
    assert!(status.success());
    assert_eq!(answer, "tool 1\n");
    // Neither of these ever says anything.
    for silent in ["sleep 3 &", "exec sleep 3"] {
        let error = ask(silent).unwrap_err().to_string();
        assert_eq!(error, "it doesn't tell its version");
    }
}
