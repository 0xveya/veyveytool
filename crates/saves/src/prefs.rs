//! Reading what other organizers stored about their folders.
use std::{collections::BTreeMap, path::Path};

pub type Prefs = BTreeMap<String, String>;

/// The Java preferences node `path` (`com/soulsspeedruns/organizer/prefs`).
#[cfg(not(windows))]
pub fn java(path: &str) -> Option<Prefs> {
    java_in(&dirs::home_dir()?.join(".java/.userPrefs"), path)
}

#[cfg_attr(windows, allow(dead_code))]
fn java_in(root: &Path, path: &str) -> Option<Prefs> {
    let text = std::fs::read_to_string(root.join(path).join("prefs.xml")).ok()?;
    Some(java_xml(&text))
}

#[cfg_attr(windows, allow(dead_code))]
fn java_xml(text: &str) -> Prefs {
    text.split("<entry ")
        .skip(1)
        .filter_map(|entry| {
            let entry = entry.split_once('>')?.0;
            let attribute = |name: &str| {
                let start = entry.find(&format!("{name}=\""))? + name.len() + 2;
                Some(unescape(entry[start..].split_once('"')?.0))
            };
            Some((attribute("key")?, attribute("value")?))
        })
        .collect()
}

/// The settings in a .NET `user.config`.
pub fn dotnet_xml(text: &str) -> Prefs {
    text.split("<setting ")
        .skip(1)
        .filter_map(|setting| {
            let name = setting.split_once("name=\"")?.1.split_once('"')?.0;
            let value = setting.split_once("<value>")?.1.split_once("</value>")?.0;
            Some((unescape(name), unescape(value)))
        })
        .collect()
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let decoded = rest.find(';').and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                name => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The Java preferences node `path` in the text of a Wine prefix's `user.reg`.
#[cfg_attr(windows, allow(dead_code))]
pub fn java_wine(registry: &str, path: &str) -> Option<Prefs> {
    let key = format!(
        "[Software\\\\JavaSoft\\\\Prefs\\\\{}]",
        path.replace('/', "\\\\")
    );
    let mut lines = registry.lines();
    lines.find(|line| {
        line.get(..key.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(&key))
    })?;
    let entries = lines.take_while(|line| !line.starts_with('['));
    let decode = |text: &str| java_registry(&wine(text));
    Some(
        entries
            .filter_map(|line| {
                let (name, value) = line.strip_prefix('"')?.split_once("\"=\"")?;
                Some((decode(name), decode(value.strip_suffix('"')?)))
            })
            .collect(),
    )
}

/// Decodes the escapes of a string in Wine's registry files.
#[cfg_attr(windows, allow(dead_code))]
fn wine(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match rest.next() {
            Some('x') => {
                let mut code = 0;
                for _ in 0..4 {
                    let Some(digit) = rest.peek().and_then(|c| c.to_digit(16)) else {
                        break;
                    };
                    code = code * 16 + digit;
                    rest.next();
                }
                out.extend(char::from_u32(code));
            }
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(c) => out.push(c),
            None => {}
        }
    }
    out
}

#[cfg(windows)]
pub fn java(path: &str) -> Option<Prefs> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
    };
    let key: Vec<u16> = format!("Software\\JavaSoft\\Prefs\\{}\0", path.replace('/', "\\"))
        .encode_utf16()
        .collect();
    let mut node: HKEY = std::ptr::null_mut();
    // SAFETY: `key` is NUL-terminated and `node` receives the opened key.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_READ, &mut node) } != 0 {
        return None;
    }
    let mut prefs = Prefs::new();
    // Java's names are at most 80 characters and values at most 8192, which
    // the escapes below can make six times longer.
    let (mut name, mut data) = (vec![0u16; 1024], vec![0u16; 8192 * 6 + 1]);
    for index in 0.. {
        let mut name_len = name.len() as u32;
        let mut data_len = (data.len() * 2) as u32;
        let mut kind = 0;
        // SAFETY: the lengths are those of the buffers, in the units asked for.
        let status = unsafe {
            RegEnumValueW(
                node,
                index,
                name.as_mut_ptr(),
                &mut name_len,
                std::ptr::null(),
                &mut kind,
                data.as_mut_ptr().cast(),
                &mut data_len,
            )
        };
        if status != 0 {
            break;
        }
        if kind == REG_SZ {
            let text = String::from_utf16_lossy(&data[..data_len as usize / 2]);
            prefs.insert(
                java_registry(&String::from_utf16_lossy(&name[..name_len as usize])),
                java_registry(text.trim_end_matches('\0')),
            );
        }
    }
    // SAFETY: `node` was opened above and isn't used again.
    unsafe { RegCloseKey(node) };
    Some(prefs)
}

/// Decodes Java's registry strings: the registry was once case-insensitive
/// and `\` separates its keys, so `/x` stands for `X`, `//` for `\`, `\` for
/// `/`, and `/uXXXX` for any other character.
fn java_registry(text: &str) -> String {
    let mut units = Vec::with_capacity(text.len());
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        let decoded = match c {
            '\\' => '/',
            '/' => match rest.next() {
                Some('/') => '\\',
                Some('u') => {
                    let code: String = rest.by_ref().take(4).collect();
                    units.extend(u16::from_str_radix(&code, 16));
                    continue;
                }
                Some(c) => c,
                None => '/',
            },
            c => c,
        };
        units.extend(decoded.encode_utf16(&mut [0; 2]).iter());
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_preferences_are_decoded() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<map MAP_XML_VERSION="1.0">
  <entry key="DSRPath" value="/home/me/saves &amp; more/&quot;a&quot; &#233;"/>
  <entry key="selectedGame" value="DSR"/>
</map>"#;
        let prefs = java_xml(xml);
        assert_eq!(prefs["DSRPath"], "/home/me/saves & more/\"a\" é");
        assert_eq!(prefs["selectedGame"], "DSR");

        assert_eq!(java_registry("/D/S/R/Path"), "DSRPath");
        assert_eq!(
            java_registry("/C:///Users//me//saves /u00e9"),
            "C:\\Users\\me\\saves é"
        );
        assert_eq!(java_registry("a\\b"), "a/b");
    }

    /// As the organizer's Windows version wrote them in Wine.
    #[test]
    fn java_preferences_are_found_in_wines_registry() {
        let registry = r#"WINE REGISTRY Version 2

[Software\\JavaSoft\\Prefs\\com] 1798047038
"other"="1"

[Software\\JavaSoft\\Prefs\\com\\soulsspeedruns\\organizer\\prefs] 1798047038
#time=1dd930353485fa8
"/D/S1/Path"="/Z://home//me//z saves"
"/D/S3/Path"="/C:///Speed /Runs///D/S3 /Gr/u00f6/u00dfe"
"init/Startup"="false"
"selected/Game"="/D/S3"

[Software\\Microsoft\\Internet Explorer\\Main] 1798047016
"Start Page"="https://www.winehq.org"
"#;
        let prefs = java_wine(registry, "com/soulsspeedruns/organizer/prefs").unwrap();
        assert_eq!(prefs["DS1Path"], r"Z:\home\me\z saves");
        assert_eq!(prefs["DS3Path"], "C:\\Speed Runs\\DS3 Größe");
        assert_eq!(prefs["selectedGame"], "DS3");
        assert_eq!(prefs.len(), 4);
        assert!(java_wine(registry, "com/speedsouls/organizer/prefs").is_none());
        assert_eq!(wine(r#"a\\b\"c\x00e9"#), "a\\b\"cé");
    }

    #[test]
    fn dotnet_settings_are_decoded() {
        let xml = r#"<setting name="profilepath" serializeAs="String">
                <value>C:\saves &amp; co</value>
            </setting><setting name="empty" serializeAs="String"><value /></setting>"#;
        let prefs = dotnet_xml(xml);
        assert_eq!(prefs["profilepath"], "C:\\saves & co");
        assert!(!prefs.contains_key("empty"));
    }
}
