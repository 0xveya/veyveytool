//! Gives setup its icon, which it also puts next to the installed app for the
//! shortcuts.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    veyveytool_windows_resource::Program {
        description: "veyveytool setup",
        file: "veyveytool-setup.exe",
    }
    .embed();
}
