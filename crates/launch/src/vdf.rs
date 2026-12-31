//! Minimal Valve KeyValues (VDF/ACF) text parser for Steam manifests and
//! configuration files. Read-only: veyveytool never writes Steam VDF files.

/// A node in a Valve KeyValues document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Table(Vec<(String, Value)>),
}

impl Value {
    /// Case-insensitive child lookup on a table.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let Self::Table(entries) = self else {
            return None;
        };
        entries
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    /// Walk a sequence of case-insensitive keys down nested tables.
    pub fn path(&self, keys: &[&str]) -> Option<&Value> {
        let mut cur = self;
        for key in keys {
            cur = cur.get(key)?;
        }
        Some(cur)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s),
            Self::Table(_) => None,
        }
    }

    pub fn as_table(&self) -> Option<&[(String, Value)]> {
        match self {
            Self::Table(entries) => Some(entries),
            Self::Text(_) => None,
        }
    }
}

/// Parse a Valve KeyValues (VDF/ACF) text document into a root table.
pub fn parse(input: &str) -> Value {
    let mut parser = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    let entries = parser.parse_entries(false);
    Value::Table(entries)
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws_and_comments(&mut self) {
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_whitespace() {
                self.pos += 1;
                continue;
            }
            if b == b'/' && self.bytes.get(self.pos + 1) == Some(&b'/') {
                while self.pos < self.bytes.len() && self.bytes[self.pos] != b'\n' {
                    self.pos += 1;
                }
                continue;
            }
            break;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws_and_comments();
        self.bytes.get(self.pos).copied()
    }

    fn read_token(&mut self) -> Option<String> {
        self.skip_ws_and_comments();
        let b = *self.bytes.get(self.pos)?;
        if b == b'"' {
            self.pos += 1;
            let mut out = String::new();
            while self.pos < self.bytes.len() {
                let c = self.bytes[self.pos];
                self.pos += 1;
                if c == b'"' {
                    return Some(out);
                }
                if c == b'\\' && self.pos < self.bytes.len() {
                    let next = self.bytes[self.pos];
                    self.pos += 1;
                    match next {
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'\\' => out.push('\\'),
                        b'"' => out.push('"'),
                        other => {
                            out.push('\\');
                            out.push(other as char);
                        }
                    }
                } else if c < 0x80 {
                    out.push(c as char);
                } else {
                    // Preserve UTF-8 sequences verbatim.
                    let start = self.pos - 1;
                    while self.pos < self.bytes.len()
                        && (self.bytes[self.pos] & 0b1100_0000) == 0b1000_0000
                    {
                        self.pos += 1;
                    }
                    out.push_str(&String::from_utf8_lossy(&self.bytes[start..self.pos]));
                }
            }
            Some(out)
        } else if b == b'{' || b == b'}' {
            None
        } else {
            let start = self.pos;
            while self.pos < self.bytes.len() {
                let c = self.bytes[self.pos];
                if c.is_ascii_whitespace() || c == b'{' || c == b'}' || c == b'"' {
                    break;
                }
                self.pos += 1;
            }
            Some(String::from_utf8_lossy(&self.bytes[start..self.pos]).into_owned())
        }
    }

    fn parse_entries(&mut self, stop_at_brace: bool) -> Vec<(String, Value)> {
        let mut entries = Vec::new();
        while let Some(b) = self.peek() {
            if b == b'}' {
                if stop_at_brace {
                    self.pos += 1;
                }
                break;
            }
            if b == b'{' {
                // Unexpected block without key: skip cleanly.
                self.pos += 1;
                let _ = self.parse_entries(true);
                continue;
            }
            let Some(key) = self.read_token() else {
                break;
            };
            match self.peek() {
                Some(b'{') => {
                    self.pos += 1;
                    let table = self.parse_entries(true);
                    entries.push((key, Value::Table(table)));
                }
                Some(b'}') | None => break,
                Some(_) => {
                    if let Some(val) = self.read_token() {
                        // Optional platform/conditional tag like `[$WIN32]`.
                        if self.peek() == Some(b'[') {
                            let _ = self.read_token();
                        }
                        entries.push((key, Value::Text(val)));
                    }
                }
            }
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nested_vdf_with_escapes_and_comments() {
        let doc = parse(
            r#"
            // comment
            "UserLocalConfigStore"
            {
                "Software"
                {
                    "Valve"
                    {
                        "Steam"
                        {
                            "apps"
                            {
                                "1245620"
                                {
                                    "LaunchOptions" "WINEDLLOVERRIDES=\"dinput8.dll=n,b\" %command%"
                                }
                            }
                        }
                    }
                }
            }
            "#,
        );
        let opts = doc
            .path(&[
                "UserLocalConfigStore",
                "Software",
                "Valve",
                "Steam",
                "apps",
                "1245620",
                "LaunchOptions",
            ])
            .and_then(Value::as_str);
        assert_eq!(opts, Some("WINEDLLOVERRIDES=\"dinput8.dll=n,b\" %command%"));
    }

    #[test]
    fn parses_toolmanifest_and_libraryfolders() {
        let doc = parse(
            r#"
            "manifest"
            {
                "version" "2"
                "commandline" "/proton %verb%"
                "require_tool_appid" "4183110"
                "compatmanager_layer_name" "proton"
            }
            "#,
        );
        let manifest = doc.get("manifest").unwrap();
        assert_eq!(
            manifest.get("require_tool_appid").and_then(Value::as_str),
            Some("4183110")
        );
        assert_eq!(
            manifest.get("commandline").and_then(Value::as_str),
            Some("/proton %verb%")
        );
    }
}
