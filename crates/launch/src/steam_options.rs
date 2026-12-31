//! Read-only parser for existing Steam `LaunchOptions` strings.
//!
//! Steam launch options are never edited; veyveytool parses them so it can
//! inform the player what Steam would run (such as `WINEDLLOVERRIDES` or
//! `protonhax`) and optionally apply or ignore them.

/// Parsed pieces of a Steam `LaunchOptions` string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SteamLaunchOptions {
    /// Original launch options string from `localconfig.vdf`.
    pub raw: String,
    /// Environment assignments found before `%command%` (`KEY=VALUE`).
    pub env: Vec<(String, String)>,
    /// Wrapper command tokens before `%command%` (e.g. `["protonhax", "init"]`).
    pub wrapper: Vec<String>,
    /// Arguments found after `%command%`.
    pub args: Vec<String>,
    /// True if the original string used shell features (`eval`, `$(...)`, pipes)
    /// that cannot be split cleanly without losing the shell transform.
    pub uses_shell: bool,
}

impl SteamLaunchOptions {
    /// Parse a Steam `LaunchOptions` string. Returns `None` when empty.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let tokens = split_shell_words(trimmed);
        let mut parsed = Self {
            raw: trimmed.to_owned(),
            ..Self::default()
        };
        parsed.uses_shell = trimmed.contains("$(")
            || trimmed.contains('`')
            || trimmed.contains('|')
            || trimmed.contains(';')
            || tokens.first().is_some_and(|t| t == "eval");

        // Locate `%command%` (case-insensitive) even inside a shell substitution
        // like `$(echo "%command%" | sed ...)`.
        let cmd_pos = tokens
            .iter()
            .position(|tok| tok.to_ascii_lowercase().contains("%command%"));

        let (before, after) = match cmd_pos {
            Some(pos) => (&tokens[..pos], &tokens[pos + 1..]),
            None => (&[][..], &tokens[..]),
        };

        let mut in_wrapper = false;
        for token in before {
            if token == "eval" && !in_wrapper {
                continue;
            }
            if !in_wrapper && let Some((k, v)) = split_env_assignment(token) {
                parsed.env.push((k.to_owned(), v.to_owned()));
            } else {
                in_wrapper = true;
                parsed.wrapper.push(token.clone());
            }
        }
        for token in after {
            if !token.is_empty() {
                parsed.args.push(token.clone());
            }
        }
        Some(parsed)
    }

    /// Short human-readable summary of notable items in Steam's launch options
    /// (e.g. `WINEDLLOVERRIDES, protonhax`).
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (k, _) in &self.env {
            if !parts.iter().any(|p| p == k) {
                parts.push(k.clone());
            }
        }
        if let Some(first) = self.wrapper.first()
            && !parts.iter().any(|p| p == first)
        {
            parts.push(first.clone());
        }
        if !self.args.is_empty() {
            parts.push(self.args.join(" "));
        }
        if parts.is_empty() {
            self.raw.clone()
        } else {
            parts.join(", ")
        }
    }
}

/// Split a string into shell-like words while preserving `$(...)` groups and
/// respecting single and double quotes.
pub fn split_shell_words(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut subshell_depth: usize = 0;
    let mut chars = input.chars().peekable();
    let mut started = false;

    while let Some(c) = chars.next() {
        if in_single {
            if c == '\'' {
                in_single = false;
            } else {
                current.push(c);
            }
            continue;
        }
        if c == '\\' && !in_single {
            if let Some(next) = chars.next() {
                current.push(next);
                started = true;
            }
            continue;
        }
        if in_double {
            if c == '"' {
                in_double = false;
            } else {
                current.push(c);
            }
            continue;
        }
        if subshell_depth > 0 {
            if c == '(' {
                subshell_depth += 1;
            } else if c == ')' {
                subshell_depth -= 1;
            }
            current.push(c);
            continue;
        }
        match c {
            '\'' => {
                in_single = true;
                started = true;
            }
            '"' => {
                in_double = true;
                started = true;
            }
            '$' if chars.peek() == Some(&'(') => {
                current.push(c);
                if let Some(open) = chars.next() {
                    current.push(open);
                }
                subshell_depth = 1;
                started = true;
            }
            c if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            _ => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(current);
    }
    words
}

/// Parse a `KEY=VALUE` token where `KEY` is a valid POSIX env var name.
pub fn split_env_assignment(token: &str) -> Option<(&str, &str)> {
    let (key, val) = token.split_once('=')?;
    if key.is_empty() {
        return None;
    }
    let mut chars = key.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some((key, val))
}

/// Parse user-entered environment variables (newline or whitespace-separated
/// `KEY=VALUE` pairs, supporting quoted values).
pub fn parse_env_text(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // If the entire line is a single `KEY=VALUE` without unquoted spaces
        // or with spaces inside value, prefer line-level assignment when there
        // is only one `=` on the line.
        let tokens = split_shell_words(trimmed);
        let mut matched_token = false;
        for token in &tokens {
            if let Some((k, v)) = split_env_assignment(token) {
                out.push((k.to_owned(), v.to_owned()));
                matched_token = true;
            }
        }
        if !matched_token && let Some((k, v)) = split_env_assignment(trimmed) {
            out.push((k.to_owned(), v.trim().to_owned()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simple_and_complex_steam_launch_options() {
        let simple = SteamLaunchOptions::parse("mangohud %COMMAND%").unwrap();
        assert_eq!(simple.wrapper, ["mangohud"]);
        assert!(simple.env.is_empty());
        assert!(!simple.uses_shell);

        let complex = SteamLaunchOptions::parse(
            r#"eval WINEDLLOVERRIDES="dinput8.dll=n,b" protonhax init $(echo "%command%" | sed 's/start_protected_game/eldenring/')"#,
        )
        .unwrap();
        assert!(complex.uses_shell);
        assert_eq!(
            complex.env,
            vec![("WINEDLLOVERRIDES".into(), "dinput8.dll=n,b".into())]
        );
        assert_eq!(complex.wrapper, vec!["protonhax", "init"]);
        assert_eq!(complex.summary(), "WINEDLLOVERRIDES, protonhax");

        let args_only = SteamLaunchOptions::parse("gamemoderun %command% -vulkan -novid").unwrap();
        assert_eq!(args_only.wrapper, vec!["gamemoderun"]);
        assert_eq!(args_only.args, vec!["-vulkan", "-novid"]);
    }

    #[test]
    fn parses_user_env_text() {
        let env = parse_env_text(
            "PROTON_NO_ESYNC=1\n# comment\nDXVK_HUD=fps WINEDLLOVERRIDES=\"dinput8=n,b\"",
        );
        assert_eq!(
            env,
            vec![
                ("PROTON_NO_ESYNC".into(), "1".into()),
                ("DXVK_HUD".into(), "fps".into()),
                ("WINEDLLOVERRIDES".into(), "dinput8=n,b".into()),
            ]
        );
    }
}
