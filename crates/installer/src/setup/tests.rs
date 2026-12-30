use super::{Choices, Setup, Step};
use crate::Layout;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::{Arc, Mutex};
use veyveytool_update::{GitHub, InstallLock};

/// What the stand-in for GitHub has released: a version, its binary and the
/// checksum listed for it.
type Release = Arc<Mutex<(&'static str, Vec<u8>, String)>>;

fn publish(release: &Release, version: &'static str, binary: &[u8]) {
    let sum = format!("{:x}", Sha256::digest(binary));
    *release.lock().unwrap() = (version, binary.to_vec(), sum);
}

fn answer(stream: &mut TcpStream, base: &str, release: &Release) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().unwrap()?;
    lines
        .take_while(|line| line.as_ref().is_ok_and(|line| !line.is_empty()))
        .for_each(drop);
    let (version, binary, sum) = release.lock().unwrap().clone();
    let name = if cfg!(windows) {
        format!("veyveytool-{version}-windows-x86_64.exe")
    } else {
        format!("veyveytool-{version}-linux-x86_64")
    };
    let body = match request.split(' ').nth(1).unwrap() {
        "/binary" => binary,
        "/sums" => format!("{sum}  {name}\n").into_bytes(),
        _ => serde_json::json!([{
            "tag_name": format!("v{version}"),
            "assets": [
                {"name": name.replace(version, "unpack"), "url": format!("{base}/unpack"), "size": 1},
                {"name": name, "url": format!("{base}/binary"), "size": binary.len()},
                {"name": "SHA256SUMS", "url": format!("{base}/sums"), "size": 1},
            ],
        }])
        .to_string()
        .into_bytes(),
    };
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    stream.write_all(&body)
}

/// The made-up home folder's files. Windows' list of installed apps is a
/// registry key of its own.
fn layout(home: &Path) -> Layout {
    if cfg!(windows) {
        let key = home.file_name().unwrap().to_string_lossy();
        Layout {
            listing: Some(format!(r"Software\veyveytool-tests\{key}")),
            ..Layout::windows(
                &home.join("local"),
                &home.join("roaming"),
                Some(&home.join("desktop")),
            )
        }
    } else {
        Layout::linux(home, &home.join("data"))
    }
}

/// What an installation consists of, as [`files`] lists it.
const INSTALLED: &[&str] = if cfg!(windows) {
    &[
        "veyveytool-setup.exe",
        "veyveytool.exe",
        "veyveytool.ico",
        "veyveytool.lnk",
    ]
} else {
    &["veyveytool", "veyveytool.desktop", "veyveytool.png"]
};

/// Setup for a made-up home folder and a stand-in for GitHub.
fn setup(home: &Path) -> (Setup, Release) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let release = Release::default();
    publish(&release, "0.5.3", b"first");
    let (published, address) = (release.clone(), base.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            // A cancelled download hangs up.
            let _ = answer(&mut stream.unwrap(), &address, &published);
        }
    });
    let layout = layout(home);
    let github = GitHub::new("owner/tool").with_api(base);
    let setup = Setup {
        locks: std::env::temp_dir().join("veyveytool-test-locks"),
        ..Setup::new(layout, github)
    };
    (setup, release)
}

fn quietly(_: Step) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// Every file below `folder`.
fn files(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        if entry.path().is_dir() {
            found.extend(files(&entry.path()));
        } else {
            found.push(entry.file_name().into_string().unwrap());
        }
    }
    found.sort();
    found
}

#[test]
fn installs_updates_and_removes_only_its_own_files() {
    let home = tempfile::tempdir().unwrap();
    let (setup, release) = setup(home.path());
    let other = setup.layout().folder().join("other");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, "someone else's").unwrap();

    assert!(!setup.is_installed());
    let mut steps = Vec::new();
    let version = setup.install(Choices::default(), &mut |step| {
        steps.push(step);
        ControlFlow::Continue(())
    });
    assert_eq!(version.unwrap(), "0.5.3");
    assert!(setup.is_installed());
    let version = String::from("0.5.3");
    assert_eq!(steps.last(), Some(&Step::Installing { version }));
    let installed = [&["other"], INSTALLED].concat();
    assert_eq!(files(home.path()), installed);

    let executable = setup.layout().executable.clone();
    publish(&release, "0.5.4", b"second");
    setup.install(Choices::default(), &mut quietly).unwrap();
    assert_eq!(std::fs::read(&executable).unwrap(), b"second");
    assert_eq!(files(home.path()), installed);

    // Repairs a file that is gone, and one the app left while updating itself.
    if cfg!(windows) {
        std::fs::remove_file(&setup.layout().launcher).unwrap();
    }
    std::fs::remove_file(&executable).unwrap();
    std::fs::write(executable.with_extension("old"), "").unwrap();
    setup.install(Choices::default(), &mut quietly).unwrap();
    assert_eq!(files(home.path()), installed);

    setup.uninstall().unwrap();
    assert_eq!(files(home.path()), ["other"]);
    assert!(setup.uninstall().is_err());
}

#[cfg(not(windows))]
#[test]
fn an_icon_the_user_picked_stays() {
    let home = tempfile::tempdir().unwrap();
    let (setup, _) = setup(home.path());
    setup.install(Choices::default(), &mut quietly).unwrap();
    std::fs::write(&setup.layout().icon, "picked").unwrap();
    setup.install(Choices::default(), &mut quietly).unwrap();
    let icon = std::fs::read(&setup.layout().icon).unwrap();
    assert_eq!(icon, b"picked");
}

#[cfg(not(windows))]
#[test]
fn an_icon_from_before_setup_stays_to_the_end() {
    let home = tempfile::tempdir().unwrap();
    let (setup, _) = setup(home.path());
    let icon = &setup.layout().icon;
    std::fs::create_dir_all(icon.parent().unwrap()).unwrap();
    // `mise run install:desktop` puts the same one there.
    let same = include_bytes!("../../../../assets/app-icon-256.png");
    for theirs in [&b"someone else's"[..], same] {
        std::fs::write(icon, theirs).unwrap();
        for _ in 0..2 {
            setup.install(Choices::default(), &mut quietly).unwrap();
        }
        setup.uninstall().unwrap();
        assert_eq!(files(home.path()), ["veyveytool.png"]);
        assert_eq!(std::fs::read(icon).unwrap(), theirs);
    }
}

#[test]
fn setup_waits_for_nobody_and_touches_nothing_meanwhile() {
    let home = tempfile::tempdir().unwrap();
    let (setup, _) = setup(home.path());
    setup.install(Choices::default(), &mut quietly).unwrap();
    let download = setup.layout().folder().join(".vt-download-abc123.tmp");
    std::fs::write(&download, "another update's").unwrap();
    let before = files(home.path());
    let other = InstallLock::take(&setup.locks, &setup.layout().executable).unwrap();
    for refused in [
        setup.install(Choices::default(), &mut quietly).unwrap_err(),
        setup.uninstall().unwrap_err(),
    ] {
        assert!(refused.to_string().contains("is running"), "{refused}");
    }
    assert_eq!(files(home.path()), before);
    drop(other);
    setup.uninstall().unwrap();
    assert!(files(home.path()).is_empty());
}

#[test]
fn a_damaged_or_cancelled_download_changes_nothing() {
    let home = tempfile::tempdir().unwrap();
    let (setup, release) = setup(home.path());
    setup.install(Choices::default(), &mut quietly).unwrap();
    let before = files(home.path());

    publish(&release, "0.5.4", b"second");
    release.lock().unwrap().1 = b"seconds".to_vec();
    let error = setup.install(Choices::default(), &mut quietly);
    let error = error.unwrap_err().to_string();
    assert!(error.contains("checksum differs"), "{error}");

    publish(&release, "0.5.4", b"second");
    let cancel = &mut |_| ControlFlow::Break(());
    assert!(setup.install(Choices::default(), cancel).is_err());

    assert_eq!(files(home.path()), before);
    let binary = std::fs::read(&setup.layout().executable).unwrap();
    assert_eq!(binary, b"first");
    setup.uninstall().unwrap();
}

#[test]
fn a_running_app_is_left_alone() {
    let home = tempfile::tempdir().unwrap();
    let (setup, release) = setup(home.path());
    // A shell, as `sleep` can be a program that looks at its own name.
    let (shell, wait) = if cfg!(windows) {
        (r"C:\Windows\System32\cmd.exe", ["/c", "pause"])
    } else {
        ("/bin/sh", ["-c", "read line"])
    };
    publish(&release, "0.5.3", &std::fs::read(shell).unwrap());
    setup.install(Choices::default(), &mut quietly).unwrap();
    let mut app = std::process::Command::new(&setup.layout().executable)
        .args(wait)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();

    let refused = [
        setup.install(Choices::default(), &mut quietly).unwrap_err(),
        setup.uninstall().unwrap_err(),
    ];
    app.kill().unwrap();
    app.wait().unwrap();
    for error in refused {
        assert!(error.to_string().contains("is running"), "{error}");
    }
    setup.uninstall().unwrap();
}

#[test]
fn a_binary_from_elsewhere_is_only_replaced_when_told() {
    let home = tempfile::tempdir().unwrap();
    let (setup, _) = setup(home.path());
    let executable = setup.layout().executable.clone();
    assert_eq!(setup.occupied(), None);
    std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
    std::fs::write(&executable, "own build").unwrap();
    assert_eq!(setup.occupied(), Some(executable.as_path()));
    let error = setup.install(Choices::default(), &mut quietly).unwrap_err();
    assert!(error.to_string().contains("already there"), "{error}");
    assert!(setup.uninstall().is_err());
    assert_eq!(std::fs::read(&executable).unwrap(), b"own build");

    setup.install(REPLACE, &mut quietly).unwrap();
    assert_eq!(setup.occupied(), None);
    assert_eq!(files(home.path()), INSTALLED);
    assert_eq!(std::fs::read(&executable).unwrap(), b"first");
    setup.uninstall().unwrap();
}

const REPLACE: Choices = Choices {
    desktop_shortcut: false,
    replace: true,
};

#[test]
fn an_installation_that_cannot_finish_is_undone() {
    let home = tempfile::tempdir().unwrap();
    let (setup, _) = setup(home.path());
    // A file where the folder of the menu entry belongs.
    let menu = setup.layout().launcher.parent().unwrap();
    std::fs::create_dir_all(menu.parent().unwrap()).unwrap();
    std::fs::write(menu, "in the way").unwrap();
    if let Some(shortcut) = &setup.layout().desktop_shortcut {
        std::fs::create_dir_all(shortcut.parent().unwrap()).unwrap();
    }
    let blocker = files(home.path());
    let everything = Choices {
        desktop_shortcut: true,
        replace: false,
    };
    assert!(setup.install(everything, &mut quietly).is_err());
    assert_eq!(files(home.path()), blocker);
    assert!(!setup.is_installed());

    let executable = &setup.layout().executable;
    std::fs::write(executable, "own build").unwrap();
    assert!(setup.install(REPLACE, &mut quietly).is_err());
    assert_eq!(std::fs::read(executable).unwrap(), b"own build");
}

/// Every value of the entry in the list of installed apps.
#[cfg(windows)]
fn listed(setup: &Setup) -> Vec<String> {
    let key = setup.layout().listing.as_deref().unwrap();
    let key = windows_registry::CURRENT_USER.open(key).unwrap();
    let values = key.values().unwrap();
    values.map(|value| format!("{value:?}")).collect()
}

#[cfg(windows)]
#[test]
fn a_desktop_shortcut_nobody_asked_for_is_not_looked_at() {
    let home = tempfile::tempdir().unwrap();
    let (setup, _) = setup(home.path());
    // A folder of its name can't be read as a file.
    let shortcut = setup.layout().desktop_shortcut.as_ref().unwrap();
    std::fs::create_dir_all(shortcut).unwrap();
    setup.install(Choices::default(), &mut quietly).unwrap();
    setup.uninstall().unwrap();
    assert!(shortcut.is_dir());
}

#[cfg(windows)]
#[test]
fn an_update_that_cannot_finish_leaves_the_old_version_listed() {
    let home = tempfile::tempdir().unwrap();
    let (setup, release) = setup(home.path());
    let desktop = setup.layout().desktop_shortcut.as_ref().unwrap();
    std::fs::create_dir_all(desktop.parent().unwrap()).unwrap();
    setup.install(Choices::default(), &mut quietly).unwrap();
    // A file in place of the menu's folder, which is written to last.
    let menu = setup.layout().launcher.parent().unwrap();
    std::fs::remove_dir_all(menu).unwrap();
    std::fs::write(menu, "in the way").unwrap();
    let before = (files(home.path()), listed(&setup));

    publish(&release, "0.5.4", b"second");
    let everything = Choices {
        desktop_shortcut: true,
        replace: false,
    };
    assert!(setup.install(everything, &mut quietly).is_err());
    assert_eq!((files(home.path()), listed(&setup)), before);
    let executable = &setup.layout().executable;
    assert_eq!(std::fs::read(executable).unwrap(), b"first");
    std::fs::remove_file(menu).unwrap();
    setup.uninstall().unwrap();
}

#[cfg(windows)]
#[test]
fn what_cannot_be_put_back_keeps_nothing_else_from_it() {
    let home = tempfile::tempdir().unwrap();
    let (setup, _) = setup(home.path());
    setup.install(Choices::default(), &mut quietly).unwrap();
    let layout = setup.layout();
    let (list, launcher) = (listed(&setup), std::fs::read(&layout.launcher).unwrap());
    let before = crate::system::Registration::now(layout, Choices::default()).unwrap();
    crate::system::register(layout, "0.9.9", Choices::default()).unwrap();
    std::fs::write(&layout.launcher, "changed").unwrap();
    // A folder can't be written over.
    std::fs::remove_file(&layout.icon).unwrap();
    std::fs::create_dir(&layout.icon).unwrap();

    let error = before.restore(layout).unwrap_err().to_string();
    assert!(error.contains("veyveytool.ico"), "{error}");
    assert_eq!(std::fs::read(&layout.launcher).unwrap(), launcher);
    assert_eq!(listed(&setup), list);
    std::fs::remove_dir(&layout.icon).unwrap();
    setup.uninstall().unwrap();
}

#[test]
fn a_failed_download_leaves_the_backup() {
    let home = tempfile::tempdir().unwrap();
    let (setup, _) = setup(home.path());
    setup.install(Choices::default(), &mut quietly).unwrap();
    let backup = setup.layout().executable.with_extension("old");
    std::fs::write(&backup, "previous").unwrap();
    let cancel = &mut |_| ControlFlow::Break(());
    assert!(setup.install(Choices::default(), cancel).is_err());
    assert_eq!(std::fs::read(&backup).unwrap(), b"previous");
    setup.uninstall().unwrap();
}

#[test]
fn a_folder_that_cannot_be_written_is_named() {
    let home = tempfile::tempdir().unwrap();
    let (setup, _) = setup(home.path());
    let folder = if cfg!(windows) { "local" } else { ".local" };
    std::fs::write(home.path().join(folder), "a file").unwrap();
    let error = setup.install(Choices::default(), &mut quietly).unwrap_err();
    assert!(error.to_string().contains("Can't write to"), "{error}");
}
