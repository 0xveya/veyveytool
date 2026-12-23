//! Makes a Windows icon of the app's PNG icons, for shortcuts and for setup's
//! own executable.
use std::path::Path;

const PNGS: [&str; 2] = [
    "../../assets/app-icon-64.png",
    "../../assets/app-icon-256.png",
];

/// An icon file holding `pngs` as they are, which Windows reads since Vista.
fn icon(pngs: &[Vec<u8>]) -> Vec<u8> {
    let count = u16::try_from(pngs.len()).unwrap();
    let mut entries = Vec::new();
    let mut offset = 6 + 16 * u32::from(count);
    for png in pngs {
        // The size is at the start of the header chunk; one byte holds it here,
        // where 0 means 256.
        let (width, height) = (png[19], png[23]);
        let length = u32::try_from(png.len()).unwrap();
        entries.extend([width, height, 0, 0]);
        entries.extend([1_u16, 32].map(u16::to_le_bytes).concat());
        entries.extend([length, offset].map(u32::to_le_bytes).concat());
        offset += length;
    }
    let header = [0, 1, count].map(u16::to_le_bytes).concat();
    [header, entries, pngs.concat()].concat()
}

fn main() {
    for file in PNGS.iter().chain(&["setup.rc"]) {
        println!("cargo:rerun-if-changed={file}");
    }
    let out = std::env::var("OUT_DIR").unwrap();
    let pngs = PNGS.map(|file| std::fs::read(file).unwrap());
    std::fs::write(Path::new(&out).join("veyveytool.ico"), icon(&pngs)).unwrap();
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        embed_resource::compile("setup.rc", embed_resource::ParamsIncludeDirs([out]))
            .manifest_required()
            .unwrap();
    }
}
