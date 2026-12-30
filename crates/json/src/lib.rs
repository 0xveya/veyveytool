//! Reads JSON for programs that have to be small, like `veyveytool-setup`.
//! What is and isn't valid, and what the errors say, is as with `serde_json`,
//! except that numbers may be larger than a float can be.
use std::fmt;

/// Anything that JSON can say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    /// A whole number that isn't negative.
    Count(u64),
    /// Any other number. Nobody needs their values yet.
    Number,
    Text(String),
    List(Vec<Value>),
    /// In the order they came in.
    Object(Vec<(String, Value)>),
}

impl Value {
    /// `Null` if this has no such key or isn't an object.
    pub fn get(&self, key: &str) -> &Self {
        let Self::Object(entries) = self else {
            return &Self::Null;
        };
        // The last one counts if there are several.
        let entry = entries.iter().rev().find(|(known, _)| known == key);
        entry.map_or(&Self::Null, |(_, value)| value)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(values) => Some(values),
            _ => None,
        }
    }

    pub fn as_count(&self) -> Option<u64> {
        match self {
            Self::Count(count) => Some(*count),
            _ => None,
        }
    }

    pub fn is_true(&self) -> bool {
        *self == Self::Bool(true)
    }
}

/// What is wrong, and up to where it was fine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error {
    what: &'static str,
    line: usize,
    column: usize,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { what, line, column } = self;
        write!(f, "{what} at line {line} column {column}")
    }
}

impl std::error::Error for Error {}

/// Reads one value, with nothing after it.
pub fn parse(json: &[u8]) -> Result<Value, Error> {
    let mut reader = Reader {
        json,
        at: 0,
        depth: 0,
    };
    let value = reader.value()?;
    match reader.skip_space() {
        Some(_) => Err(reader.wrong_here("trailing characters")),
        None => Ok(value),
    }
}

/// Where the text ends too early.
const END: &str = "EOF while parsing a value";
const END_OF_TEXT: &str = "EOF while parsing a string";

struct Reader<'a> {
    json: &'a [u8],
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    /// Something is wrong with what was just read.
    fn wrong(&self, what: &'static str) -> Error {
        let read = &self.json[..self.at];
        let mut lines = read.split(|byte| *byte == b'\n');
        Error {
            what,
            line: lines.clone().count(),
            column: lines.next_back().map_or(0, <[u8]>::len),
        }
    }

    /// Something is wrong with what comes next.
    fn wrong_here(&self, what: &'static str) -> Error {
        let at = (self.at + 1).min(self.json.len());
        Self { at, ..*self }.wrong(what)
    }

    fn peek(&self) -> Option<u8> {
        self.json.get(self.at).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        Some(byte)
    }

    /// Goes to what isn't space and returns it.
    fn skip_space(&mut self) -> Option<u8> {
        self.skip(|byte| matches!(byte, b' ' | b'\n' | b'\t' | b'\r'));
        self.peek()
    }

    fn skip(&mut self, is_it: fn(u8) -> bool) {
        while self.peek().is_some_and(is_it) {
            self.at += 1;
        }
    }

    fn value(&mut self) -> Result<Value, Error> {
        match self.skip_space() {
            None => Err(self.wrong_here(END)),
            Some(b'n') => self.word("null", Value::Null),
            Some(b't') => self.word("true", Value::Bool(true)),
            Some(b'f') => self.word("false", Value::Bool(false)),
            Some(b'"') => {
                self.at += 1;
                self.text().map(Value::Text)
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(open @ (b'[' | b'{')) => {
                const DEEPEST: usize = 127;
                if self.depth == DEEPEST {
                    return Err(self.wrong_here("recursion limit exceeded"));
                }
                self.at += 1;
                self.depth += 1;
                let value = if open == b'[' {
                    self.list()?
                } else {
                    self.object()?
                };
                self.depth -= 1;
                Ok(value)
            }
            Some(_) => Err(self.wrong_here("expected value")),
        }
    }

    fn word(&mut self, word: &str, value: Value) -> Result<Value, Error> {
        for letter in word.bytes() {
            match self.next() {
                Some(next) if next == letter => {}
                Some(_) => return Err(self.wrong("expected ident")),
                None => return Err(self.wrong(END)),
            }
        }
        Ok(value)
    }

    fn list(&mut self) -> Result<Value, Error> {
        let mut values = Vec::new();
        loop {
            match self.skip_space() {
                None => return Err(self.wrong_here("EOF while parsing a list")),
                Some(b']') => break,
                Some(b',') if !values.is_empty() => {
                    self.at += 1;
                    if self.skip_space() == Some(b']') {
                        return Err(self.wrong_here("trailing comma"));
                    }
                }
                Some(_) if values.is_empty() => {}
                Some(_) => return Err(self.wrong_here("expected `,` or `]`")),
            }
            values.push(self.value()?);
        }
        self.at += 1;
        Ok(Value::List(values))
    }

    fn object(&mut self) -> Result<Value, Error> {
        const END_OF_OBJECT: &str = "EOF while parsing an object";
        let mut entries = Vec::new();
        loop {
            match self.skip_space() {
                None => return Err(self.wrong_here(END_OF_OBJECT)),
                Some(b'}') => break,
                Some(b',') if !entries.is_empty() => {
                    self.at += 1;
                    if self.skip_space() == Some(b'}') {
                        return Err(self.wrong_here("trailing comma"));
                    }
                }
                Some(_) if entries.is_empty() => {}
                Some(_) => return Err(self.wrong_here("expected `,` or `}`")),
            }
            match self.peek() {
                None => return Err(self.wrong_here(END)),
                Some(b'"') => self.at += 1,
                Some(_) => return Err(self.wrong_here("key must be a string")),
            }
            let key = self.text()?;
            match self.skip_space() {
                None => return Err(self.wrong_here(END_OF_OBJECT)),
                Some(b':') => self.at += 1,
                Some(_) => return Err(self.wrong_here("expected `:`")),
            }
            entries.push((key, self.value()?));
        }
        self.at += 1;
        Ok(Value::Object(entries))
    }

    fn number(&mut self) -> Result<Value, Error> {
        const WRONG: &str = "invalid number";
        let start = self.at;
        let is_digit = |byte: u8| byte.is_ascii_digit();
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.next() {
            None => return Err(self.wrong(END)),
            Some(b'0') if self.peek().is_some_and(is_digit) => {
                return Err(self.wrong_here(WRONG));
            }
            Some(b'0') => {}
            Some(b'1'..=b'9') => self.skip(is_digit),
            Some(_) => return Err(self.wrong(WRONG)),
        }
        let whole = &self.json[start..self.at];
        let mut is_whole = true;
        if self.peek() == Some(b'.') {
            is_whole = false;
            self.at += 1;
            match self.peek() {
                None => return Err(self.wrong_here(END)),
                Some(byte) if is_digit(byte) => self.skip(is_digit),
                Some(_) => return Err(self.wrong_here(WRONG)),
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            is_whole = false;
            self.at += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.at += 1;
            }
            match self.next() {
                None => return Err(self.wrong(END)),
                Some(byte) if is_digit(byte) => self.skip(is_digit),
                Some(_) => return Err(self.wrong(WRONG)),
            }
        }
        let count = str::from_utf8(whole).ok().filter(|_| is_whole);
        let count = count.and_then(|count| count.parse().ok());
        Ok(count.map_or(Value::Number, Value::Count))
    }

    /// The rest of a string.
    fn text(&mut self) -> Result<String, Error> {
        let mut text = Vec::new();
        loop {
            match self.next() {
                None => return Err(self.wrong(END_OF_TEXT)),
                Some(b'"') => break,
                Some(b'\\') => {
                    let letter = self.escaped()?;
                    text.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
                }
                Some(0..0x20) => {
                    return Err(self.wrong(
                        "control character (\\u0000-\\u001F) found while parsing a string",
                    ));
                }
                Some(byte) => text.push(byte),
            }
        }
        String::from_utf8(text).map_err(|error| {
            let mut wrong = self.wrong("invalid unicode code point");
            // At the first byte that isn't UTF-8, unless something was escaped.
            let good = error.utf8_error().valid_up_to();
            let bad = error.as_bytes().len() - good;
            wrong.column = wrong.column.saturating_sub(bad);
            wrong
        })
    }

    fn escaped(&mut self) -> Result<char, Error> {
        const LONE: &str = "lone leading surrogate in hex escape";
        let first = match self.next() {
            None => return Err(self.wrong(END_OF_TEXT)),
            Some(byte @ (b'"' | b'\\' | b'/')) => return Ok(byte.into()),
            Some(b'b') => return Ok('\x08'),
            Some(b'f') => return Ok('\x0c'),
            Some(b'n') => return Ok('\n'),
            Some(b'r') => return Ok('\r'),
            Some(b't') => return Ok('\t'),
            Some(b'u') => self.hex()?,
            Some(_) => return Err(self.wrong("invalid escape")),
        };
        if let 0xd800..0xdc00 = first {
            // The other half of the letter has to come right after it.
            for expected in *b"\\u" {
                match self.next() {
                    None => return Err(self.wrong(END_OF_TEXT)),
                    Some(byte) if byte == expected => {}
                    Some(_) => return Err(self.wrong("unexpected end of hex escape")),
                }
            }
            let second = self.hex()?;
            let half = second.checked_sub(0xdc00).filter(|half| *half < 0x400);
            let half = half.ok_or_else(|| self.wrong(LONE))?;
            let letter = 0x10000 + ((first - 0xd800) << 10) + half;
            return char::from_u32(letter).ok_or_else(|| self.wrong(LONE));
        }
        char::from_u32(first).ok_or_else(|| self.wrong(LONE))
    }

    fn hex(&mut self) -> Result<u32, Error> {
        let Some(digits) = self.json[self.at..].first_chunk::<4>() else {
            self.at = self.json.len();
            return Err(self.wrong(END_OF_TEXT));
        };
        self.at += 4;
        let mut digits = digits.iter().map(|digit| char::from(*digit).to_digit(16));
        let number = digits.try_fold(0, |number, digit| Some(number * 16 + digit?));
        number.ok_or_else(|| self.wrong("invalid escape"))
    }
}

#[cfg(test)]
mod tests {
    use super::{Value, parse};
    use serde_json::Value as Theirs;

    fn is_same(own: &Value, theirs: &Theirs) -> bool {
        match (own, theirs) {
            (Value::Null, Theirs::Null) => true,
            (Value::Bool(own), Theirs::Bool(theirs)) => own == theirs,
            (Value::Count(own), Theirs::Number(theirs)) => theirs.as_u64() == Some(*own),
            (Value::Number, Theirs::Number(theirs)) => theirs.as_u64().is_none(),
            (Value::Text(own), Theirs::String(theirs)) => own == theirs,
            (Value::List(own), Theirs::Array(theirs)) => {
                own.len() == theirs.len() && own.iter().zip(theirs).all(|(o, t)| is_same(o, t))
            }
            (Value::Object(own), Theirs::Object(theirs)) => {
                let mut keys: Vec<_> = own.iter().map(|(key, _)| key).collect();
                keys.sort_unstable();
                keys.dedup();
                keys.len() == theirs.len()
                    && theirs
                        .iter()
                        .all(|(key, value)| is_same(this(own, key), value))
            }
            _ => false,
        }
    }

    fn this<'a>(entries: &'a [(String, Value)], key: &str) -> &'a Value {
        let entry = entries.iter().rfind(|(known, _)| known == key);
        &entry.expect("a key it has").1
    }

    fn compare(json: &[u8]) {
        let shown = String::from_utf8_lossy(json);
        match (parse(json), serde_json::from_slice(json)) {
            (Ok(own), Ok(theirs)) => assert!(is_same(&own, &theirs), "{shown}: {own:?}"),
            (Err(own), Err(theirs)) => assert_eq!(own.to_string(), theirs.to_string(), "{shown}"),
            (Ok(_), Err(theirs)) if theirs.to_string().contains("out of range") => {}
            (own, theirs) => panic!("{shown}: {own:?} instead of {theirs:?}"),
        }
    }

    const GOOD: &str = r#" [{"tag_name": "v0.7.5", "draft": false, "id": 18446744073709551615,
        "assets": [], "body": "a\r\n\"b\" \/ \\ \u00e9\ud83c\udfae\b\f\t é 🎮",	"none": null},
        -1, 0, 0.5, 1e5, 1.25E-3, 18446744073709551616, [[true], {}], {"a": 1, "a": 2}]
    "#;

    /// Every start of a text, and the text with any one byte changed.
    #[test]
    fn values_and_errors_are_those_of_serde_json() {
        compare(GOOD.as_bytes());
        for end in 0..GOOD.len() {
            compare(&GOOD.as_bytes()[..end]);
        }
        let mut json = GOOD.as_bytes().to_vec();
        for at in 0..json.len() {
            let before = json[at];
            for byte in *b"\"\\,:[]{}0-.eEu+ntfd/ \n\x00\x1f\x7f\xff\xc3" {
                json[at] = byte;
                compare(&json);
            }
            json[at] = before;
        }
    }

    #[test]
    fn surrogates_need_each_other() {
        for text in [
            r#""\ud83c""#,
            r#""\ud83c\n""#,
            r#""\ud83c\u0041""#,
            r#""\udfae""#,
            r#""\ud83cx""#,
            r#""\ud83c\"#,
            r#""\u12"#,
            r#""\uzzzz""#,
        ] {
            compare(text.as_bytes());
        }
    }

    #[test]
    fn lists_only_go_so_deep() {
        for depth in [126, 127, 128, 129] {
            let json = "[".repeat(depth) + &"]".repeat(depth);
            compare(json.as_bytes());
        }
    }

    #[test]
    fn what_is_missing_is_null() {
        let value = parse(br#"{"a": [1, "x", true]}"#).unwrap();
        let [one, text, yes] = value.get("a").as_list().unwrap() else {
            panic!("three values");
        };
        assert_eq!(one.as_count(), Some(1));
        assert_eq!(text.as_str(), Some("x"));
        assert!(yes.is_true());
        assert_eq!(value.get("b"), &Value::Null);
        assert_eq!(value.get("b").get("c").as_str(), None);
    }
}
