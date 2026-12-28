//! The licences of the software and data inside the published binaries.
use std::io::{self, Write};

/// One text for the app and its setup, compressed as it is most of a megabyte.
/// Builds without `VEYVEYTOOL_NOTICES` only say how to make it.
const DEFLATED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/notices.deflate"));

/// The licences as plain text.
fn text() -> Vec<u8> {
    miniz_oxide::inflate::decompress_to_vec(DEFLATED).expect("build.rs compressed it")
}

/// Prints the licences. A reader that stops early, like `head`, isn't an error.
pub fn print() -> io::Result<()> {
    match io::stdout().lock().write_all(&text()) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        done => done,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_licences_come_out_as_they_went_in() {
        let text = String::from_utf8(super::text()).unwrap();
        assert_eq!(text, include_str!(concat!(env!("OUT_DIR"), "/notices.txt")));
        assert!(text.ends_with('\n'));
    }
}
