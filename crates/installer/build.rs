//! Gives setup its icon, which it also puts next to the installed app for the
//! shortcuts, and has it linked small and safe.
use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=linux.ld");
    veyveytool_windows_resource::Program {
        description: "veyveytool setup",
        file: "veyveytool-setup.exe",
    }
    .embed();
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        // Setup runs where it was downloaded to. Only take libraries from
        // System32, not from whatever else is there.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    // The profile that releases are built with.
    let is_small = env::var("OPT_LEVEL").is_ok_and(|level| level == "z");
    if is_small && env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "linux") {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/linux.ld");
        for option in [
            &format!("-T,{script}"),
            "--no-eh-frame-hdr",
            // Functions with the same code are one.
            "--icf=all",
        ] {
            println!("cargo:rustc-link-arg-bins=-Wl,{option}");
        }
    }
}
