//! Records where this binary came from, for the in-app updater: the git commit
//! it was built from, the remote it tracks and the source checkout. On Windows
//! it also gives the binary its icon and version.
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// An environment variable that is set to something.
fn given(name: &str) -> Option<String> {
    println!("cargo:rerun-if-env-changed={name}");
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn main() {
    veyveytool_windows_resource::Program {
        description: "veyveytool",
        file: "veyveytool.exe",
    }
    .embed();
    let commit = git(&["rev-parse", "HEAD"]).unwrap_or_default();
    // Uncommitted changes make the build differ from its commit.
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some();
    // These name the upstream when the checkout's origin isn't it (e.g. Cargo's
    // git cache for `cargo install --git`, or a fork the updater builds in).
    let remote = given("VEYVEYTOOL_UPDATE_REMOTE")
        .or_else(|| git(&["config", "--get", "remote.origin.url"]))
        .unwrap_or_default();
    let branch = given("VEYVEYTOOL_UPDATE_BRANCH")
        .or_else(|| {
            let head = git(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])?;
            head.strip_prefix("origin/").map(str::to_owned)
        })
        .unwrap_or_else(|| "master".into());
    // `release` for published binaries (set by the release build); `source` otherwise.
    println!("cargo:rerun-if-env-changed=VEYVEYTOOL_INSTALL_KIND");
    let kind = std::env::var("VEYVEYTOOL_INSTALL_KIND").unwrap_or_else(|_| "source".into());
    println!("cargo:rustc-env=VEYVEYTOOL_INSTALL_KIND={kind}");
    println!("cargo:rustc-env=VEYVEYTOOL_COMMIT={commit}");
    println!("cargo:rustc-env=VEYVEYTOOL_DIRTY={dirty}");
    println!("cargo:rustc-env=VEYVEYTOOL_REMOTE={remote}");
    println!("cargo:rustc-env=VEYVEYTOOL_BRANCH={branch}");
    println!(
        "cargo:rustc-env=VEYVEYTOOL_SOURCE={}",
        std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default()
    );
    // Rebuild the stamp when HEAD moves (git and jj both update these).
    if let Some(dir) = git(&["rev-parse", "--git-dir"]) {
        println!("cargo:rerun-if-changed={dir}/HEAD");
        println!("cargo:rerun-if-changed={dir}/refs/heads");
        println!("cargo:rerun-if-changed={dir}/index");
    }
}
