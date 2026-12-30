//! With the `bundle-dll` feature, builds `veyveytool-overlay-dll` for 64-bit
//! Windows in a nested cargo and leaves it at `$OUT_DIR/overlay.dll` for
//! `include_bytes!`. Every failure is soft: the file is then empty, the app
//! still builds and reports at runtime that the overlay is unavailable. A DLL
//! that games can't load counts as a failure.
//!
//! - `VEYVEYTOOL_REQUIRE_OVERLAY_DLL=1` makes failures stop the build.
//! - `VEYVEYTOOL_OVERLAY_DLL=<path>` embeds a prebuilt DLL instead.
//! - On a Windows MSVC host the DLL is built for the host target; elsewhere for
//!   `x86_64-pc-windows-gnu` (needs `rustup target add x86_64-pc-windows-gnu`
//!   and mingw-w64's `x86_64-w64-mingw32-gcc`).
//! - The nested build uses `<target dir>/overlay-dll`, shared by all profiles.
use std::path::{Path, PathBuf};
use std::process::Command;

// The app checks the same when asked: `veyveytool agent overlay bundled`.
#[allow(dead_code)]
#[path = "src/pe.rs"]
mod pe;

/// Flags that make the DLL self-contained: no libstdc++/libgcc/winpthread DLLs
/// next to the game. Separated by 0x1f as `CARGO_ENCODED_RUSTFLAGS` wants.
/// For GNU, imgui's C++ runtime is linked from the static archives (the cc
/// crate's own `-lstdc++` is turned off with an empty `CXXSTDLIB`, because
/// rustc would link it dynamically).
fn static_flags(target: &str) -> String {
    if !target.ends_with("-gnu") {
        return "-Ctarget-feature=+crt-static".into();
    }
    [
        "-Ctarget-feature=+crt-static",
        "-Clink-arg=-static-libgcc",
        "-Clink-arg=-l:libstdc++.a",
        "-Clink-arg=-lgcc_eh",
        "-Clink-arg=-l:libwinpthread.a",
        // Appended after rustc's system libraries, so repeat what the
        // archives above still need.
        "-Clink-arg=-lmingw32",
        "-Clink-arg=-lgcc",
        "-Clink-arg=-lmingwex",
        "-Clink-arg=-lmsvcrt",
        "-Clink-arg=-lkernel32",
    ]
    .join("\x1f")
}

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let dll = out.join("overlay.dll");
    println!("cargo:rerun-if-env-changed=VEYVEYTOOL_OVERLAY_DLL");
    println!("cargo:rerun-if-env-changed=VEYVEYTOOL_REQUIRE_OVERLAY_DLL");
    if std::env::var_os("CARGO_FEATURE_BUNDLE_DLL").is_none() {
        std::fs::write(&dll, []).unwrap();
        return;
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf();
    for watched in ["crates/overlay-dll", "crates/overlay", "Cargo.lock"] {
        println!("cargo:rerun-if-changed={}", root.join(watched).display());
    }
    let result = match std::env::var_os("VEYVEYTOOL_OVERLAY_DLL") {
        Some(path) => std::fs::copy(&path, &dll)
            .map(|_| ())
            .map_err(|e| format!("{}: {e}", Path::new(&path).display())),
        None => build(&root, &out, &dll),
    };
    let result = result.and_then(|()| {
        let failed = |e: std::io::Error| format!("{}: {e}", dll.display());
        let mut bytes = std::fs::read(&dll).map_err(failed)?;
        let fixed = pe::drop_tls_relocations(&mut bytes).map_err(|e| format!("{e:#}"))?;
        if fixed > 0 {
            std::fs::write(&dll, &bytes).map_err(failed)?;
        }
        pe::check_relocations(&bytes).map_err(|e| format!("{e:#}"))
    });
    if let Err(reason) = result {
        let required = std::env::var("VEYVEYTOOL_REQUIRE_OVERLAY_DLL")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        assert!(
            !required,
            "overlay DLL build failed with VEYVEYTOOL_REQUIRE_OVERLAY_DLL set: {reason}"
        );
        println!("cargo:warning=overlay DLL not bundled (in-game drawing unavailable): {reason}");
        std::fs::write(&dll, []).unwrap();
    }
}

fn build(root: &Path, out: &Path, dll: &Path) -> Result<(), String> {
    let host = std::env::var("HOST").unwrap_or_default();
    let target = if host.ends_with("windows-msvc") {
        host.as_str()
    } else {
        "x86_64-pc-windows-gnu"
    };
    // OUT_DIR is <target dir>/<profile>/build/<pkg>[-/]<hash>/out.
    let target_dir = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(|build| build.parent()?.parent())
        .map_or_else(|| out.join("dll-target"), |t| t.join("overlay-dll"));
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "--release",
            "-p",
            "veyveytool-overlay-dll",
            "--target",
            target,
        ])
        .arg("--target-dir")
        .arg(&target_dir)
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        // The outer build's flags are for the host; the DLL gets its own.
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_RUSTFLAGS")
        .env("CARGO_ENCODED_RUSTFLAGS", static_flags(target))
        .env(format!("CXXSTDLIB_{}", target.replace('-', "_")), "");
    let output = command
        .output()
        .map_err(|e| format!("could not run cargo: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let hint = if stderr.contains("target may not be installed")
            || stderr.contains("can't find crate for `core`")
        {
            format!(" (install it with `rustup target add {target}`)")
        } else if stderr.contains("linker `x86_64-w64-mingw32-gcc` not found") {
            " (install mingw-w64 for x86_64-w64-mingw32-gcc)".into()
        } else if stderr.contains("__gthr_win32") {
            " (needs mingw-w64's posix variant: on Debian and Ubuntu, choose it with \
             `update-alternatives --config` for x86_64-w64-mingw32-gcc and -g++)"
                .into()
        } else {
            String::new()
        };
        let last = stderr
            .lines()
            .filter(|l| l.contains("error"))
            .take(3)
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(format!("building for {target} failed{hint}: {last}"));
    }
    let built = target_dir
        .join(target)
        .join("release")
        .join("veyveytool_overlay_dll.dll");
    std::fs::copy(&built, dll).map_err(|e| format!("{}: {e}", built.display()))?;
    Ok(())
}
