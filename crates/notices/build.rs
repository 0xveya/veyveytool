//! Compresses the file that `VEYVEYTOOL_NOTICES` names for `lib.rs`.
use std::path::Path;

const DEVELOPMENT: &str = "This is a development build. `mise run notices` writes the licences.\n";

fn main() {
    println!("cargo:rerun-if-env-changed=VEYVEYTOOL_NOTICES");
    let text = match std::env::var_os("VEYVEYTOOL_NOTICES") {
        Some(file) if !file.is_empty() => {
            println!("cargo:rerun-if-changed={}", Path::new(&file).display());
            std::fs::read_to_string(&file)
                .unwrap_or_else(|error| panic!("{}: {error}", Path::new(&file).display()))
        }
        _ => DEVELOPMENT.to_owned(),
    };
    let compressed = miniz_oxide::deflate::compress_to_vec(text.as_bytes(), 9);
    let out = std::env::var_os("OUT_DIR").unwrap();
    let out = Path::new(&out);
    std::fs::write(out.join("notices.deflate"), compressed).unwrap();
    // Only the test includes this one.
    std::fs::write(out.join("notices.txt"), text).unwrap();
}
