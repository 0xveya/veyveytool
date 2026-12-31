//! With the `bundle-mod-host` feature, cross-compiles `veyveytool-mod-bootstrap`
//! and `veyveytool-mod-host-dll` for 64-bit Windows and embeds both in `$OUT_DIR`
//! for `include_bytes!`. Failures are soft (leaving empty placeholders) unless
//! `VEYVEYTOOL_REQUIRE_MOD_HOST=1` is set.

use std::path::{Path, PathBuf};
use std::process::Command;

#[allow(dead_code)]
#[path = "src/pe.rs"]
mod pe;

const INIT_EXPORT: &str = "vt_mod_host_init";

fn static_flags(target: &str) -> String {
    if !target.ends_with("-gnu") {
        return ["-Ctarget-feature=+crt-static", "-Cstrip=symbols"].join("\x1f");
    }
    [
        "-Ctarget-feature=+crt-static",
        "-Cstrip=symbols",
        "-Clink-arg=-static-libgcc",
        "-Clink-arg=-lgcc_eh",
        "-Clink-arg=-l:libwinpthread.a",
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
    let bootstrap_out = out.join("mod-bootstrap.exe");
    let dll_out = out.join("mod-host.dll");

    println!("cargo:rerun-if-env-changed=VEYVEYTOOL_MOD_BOOTSTRAP_EXE");
    println!("cargo:rerun-if-env-changed=VEYVEYTOOL_MOD_HOST_DLL");
    println!("cargo:rerun-if-env-changed=VEYVEYTOOL_REQUIRE_MOD_HOST");

    if std::env::var_os("CARGO_FEATURE_BUNDLE_MOD_HOST").is_none() {
        std::fs::write(&bootstrap_out, []).unwrap();
        std::fs::write(&dll_out, []).unwrap();
        return;
    }

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf();
    for watched in ["crates/mod-bootstrap", "crates/mod-host-dll", "Cargo.lock"] {
        println!("cargo:rerun-if-changed={}", root.join(watched).display());
    }

    let result = build_or_copy(&root, &out, &bootstrap_out, &dll_out).and_then(|()| {
        let failed = |e: std::io::Error| format!("{}: {e}", dll_out.display());
        let mut bytes = std::fs::read(&dll_out).map_err(failed)?;
        let fixed = pe::drop_tls_relocations(&mut bytes).map_err(|e| format!("{e:#}"))?;
        if fixed > 0 {
            std::fs::write(&dll_out, &bytes).map_err(failed)?;
        }
        pe::check_relocations(&bytes).map_err(|e| format!("{e:#}"))?;
        pe::export_rva(&bytes, INIT_EXPORT)
            .map(|_| ())
            .map_err(|e| format!("{e:#}"))
    });

    if let Err(reason) = result {
        let required = std::env::var("VEYVEYTOOL_REQUIRE_MOD_HOST")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        assert!(
            !required,
            "mod host build failed with VEYVEYTOOL_REQUIRE_MOD_HOST set: {reason}"
        );
        println!("cargo:warning=mod host not bundled (managed mod loading unavailable): {reason}");
        std::fs::write(&bootstrap_out, []).unwrap();
        std::fs::write(&dll_out, []).unwrap();
    }
}

fn build_or_copy(
    root: &Path,
    out: &Path,
    bootstrap_out: &Path,
    dll_out: &Path,
) -> Result<(), String> {
    if let (Some(b), Some(d)) = (
        std::env::var_os("VEYVEYTOOL_MOD_BOOTSTRAP_EXE"),
        std::env::var_os("VEYVEYTOOL_MOD_HOST_DLL"),
    ) {
        std::fs::copy(&b, bootstrap_out)
            .map_err(|e| format!("{}: {e}", Path::new(&b).display()))?;
        std::fs::copy(&d, dll_out).map_err(|e| format!("{}: {e}", Path::new(&d).display()))?;
        return Ok(());
    }

    let host = std::env::var("HOST").unwrap_or_default();
    let target = if host.ends_with("windows-msvc") {
        host.as_str()
    } else {
        "x86_64-pc-windows-gnu"
    };
    let target_dir = out
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == "build"))
        .and_then(|build| build.parent()?.parent())
        .map_or_else(|| out.join("mod-host-target"), |t| t.join("mod-host"));

    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "--release",
            "-p",
            "veyveytool-mod-bootstrap",
            "-p",
            "veyveytool-mod-host-dll",
            "--target",
            target,
        ])
        .arg("--target-dir")
        .arg(&target_dir)
        .arg("--manifest-path")
        .arg(root.join("Cargo.toml"))
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_RUSTFLAGS")
        .env("CARGO_ENCODED_RUSTFLAGS", static_flags(target));

    let output = command
        .output()
        .map_err(|e| format!("could not run cargo: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let last = stderr
            .lines()
            .filter(|l| l.contains("error"))
            .take(4)
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(format!("building mod host for {target} failed: {last}"));
    }

    let release_dir = target_dir.join(target).join("release");
    let built_boot = release_dir.join("veyveytool-mod-bootstrap.exe");
    let built_dll = release_dir.join("veyveytool_mod_host_dll.dll");
    std::fs::copy(&built_boot, bootstrap_out)
        .map_err(|e| format!("{}: {e}", built_boot.display()))?;
    std::fs::copy(&built_dll, dll_out).map_err(|e| format!("{}: {e}", built_dll.display()))?;
    Ok(())
}
