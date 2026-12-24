//! Command lines for freedesktop.org desktop entries.
use anyhow::{Result, ensure};

/// The value of `Exec` that runs `arguments`, the program first:
/// <https://specifications.freedesktop.org/desktop-entry-spec/latest/exec-variables.html>
pub fn exec<'a>(arguments: impl IntoIterator<Item = &'a str>) -> Result<String> {
    let mut line = String::new();
    for argument in arguments {
        // An entry has no way to write them.
        ensure!(
            !argument.contains(char::is_control),
            "A menu entry can't start {argument:?}"
        );
        if !line.is_empty() {
            line.push(' ');
        }
        quote(argument, &mut line);
    }
    Ok(line)
}

fn quote(argument: &str, out: &mut String) {
    let plain = |c: char| c.is_alphanumeric() || "/._-+@:,".contains(c);
    if !argument.is_empty() && argument.chars().all(plain) {
        return out.push_str(argument);
    }
    out.push('"');
    for c in argument.chars() {
        match c {
            // Escaped once for the argument and once more as a string value.
            '"' | '`' | '$' => out.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '\\' => out.push_str(r"\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::exec;

    #[test]
    fn only_unusual_arguments_are_quoted() {
        for (argument, expected) in [
            ("/usr/bin/veyveytool", "/usr/bin/veyveytool"),
            ("/home/my files/x", "\"/home/my files/x\""),
            ("it's", "\"it's\""),
            ("/a$b", r#""/a\\$b""#),
            (r"/a\b", r#""/a\\\\b""#),
            ("/50%/x", "\"/50%%/x\""),
            ("", "\"\""),
        ] {
            assert_eq!(exec([argument]).unwrap(), expected);
        }
        let line = exec(["/x", "run", "a b"]).unwrap();
        assert_eq!(line, "/x run \"a b\"");
    }

    #[test]
    fn a_line_break_cannot_add_a_key() {
        assert!(exec(["/x", "a\nHidden=true"]).is_err());
    }
}
