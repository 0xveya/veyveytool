#![doc = include_str!("../README.md")]
use std::path::{Path, PathBuf};

const PNGS: [&[u8]; 2] = [
    include_bytes!("../../../assets/app-icon-64.png"),
    include_bytes!("../../../assets/app-icon-256.png"),
];

/// The executable a build script is for.
pub struct Program {
    /// What Windows calls it, e.g. in Task Manager.
    pub description: &'static str,
    /// The name of its file.
    pub file: &'static str,
}

impl Program {
    /// Writes `veyveytool.ico` to `OUT_DIR` and, when building for Windows,
    /// links the icon, the names and the package's version into the binary.
    ///
    /// # Panics
    /// When that fails, which ends the build script.
    pub fn embed(&self) {
        let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
        std::fs::write(out.join("veyveytool.ico"), icon(&PNGS)).unwrap();
        if std::env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
            let script = out.join("program.rc");
            let version = std::env::var("CARGO_PKG_VERSION").unwrap();
            std::fs::write(&script, self.script(&version)).unwrap();
            embed(&script, &out);
        }
    }

    /// The resource script. GPUI loads the icon with the number 1 for its
    /// windows.
    fn script(&self, version: &str) -> String {
        let Self { description, file } = self;
        // 0.5.9 is 0,5,9,0 here.
        let numbers = version.split(['-', '+']).next().unwrap().replace('.', ",");
        format!(
            r#"1 ICON "veyveytool.ico"

1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILETYPE 0x1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "FileDescription", "{description}"
            VALUE "ProductName", "veyveytool"
            VALUE "OriginalFilename", "{file}"
            VALUE "FileVersion", "{version}"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
        )
    }
}

fn embed(script: &Path, out: &Path) {
    embed_resource::compile(script, embed_resource::ParamsIncludeDirs([out]))
        .manifest_required()
        .unwrap();
}

/// An icon file holding `pngs` as they are, which Windows reads since Vista.
fn icon(pngs: &[&[u8]]) -> Vec<u8> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_points_at_its_pictures() {
        let icon = icon(&PNGS);
        assert_eq!(icon[..6], [0, 0, 1, 0, 2, 0]);
        for (entry, png) in icon[6..].chunks(16).zip(PNGS) {
            let number = |at: usize| {
                let bytes = entry[at..at + 4].try_into().unwrap();
                usize::try_from(u32::from_le_bytes(bytes)).unwrap()
            };
            let (length, start) = (number(8), number(12));
            assert!(icon[start..start + length] == *png);
        }
        assert_eq!((icon[6], icon[22]), (64, 0));
    }

    #[test]
    fn the_script_has_the_version_in_both_forms() {
        let program = Program {
            description: "veyveytool setup",
            file: "veyveytool-setup.exe",
        };
        let script = program.script("0.5.9-rc.1");
        assert!(script.contains("FILEVERSION 0,5,9,0\n"));
        assert!(script.contains(r#""FileVersion", "0.5.9-rc.1""#));
        assert!(script.contains(r#""FileDescription", "veyveytool setup""#));
    }
}
