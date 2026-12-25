//! Portable, script-scoped AI symbol names, independent of presentation and installation paths.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, io::Write as _, ops::Range, path::Path};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Memory,
    Timer,
    Flag,
    Function,
    StateGroup,
    State,
    Local,
    Global,
    Goal,
    Attack,
    Effect,
    Region,
}

/// The script of names that every script of a game shares.
const WHOLE_GAME: &str = "*";

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Key {
    pub game: String,
    pub script: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    pub kind: Kind,
    pub raw: String,
}

#[derive(Clone, Debug)]
pub struct Scope {
    pub game: String,
    pub script: String,
    pub function: Option<String>,
    pub locals: BTreeSet<String>,
    pub functions: BTreeSet<String>,
}

impl Key {
    /// A special effect's, which is the same one all over the game.
    pub fn effect(game: &str, effect: i64) -> Self {
        Self {
            game: game.into(),
            script: WHOLE_GAME.into(),
            function: None,
            kind: Kind::Effect,
            raw: effect.to_string(),
        }
    }

    /// The number with what it is the number of, for names of numbers that
    /// say nothing by themselves.
    pub fn describe(&self) -> String {
        match self.kind {
            Kind::Effect => format!("special effect {}", self.raw),
            Kind::Region => format!("region {}", self.raw),
            _ => self.raw.clone(),
        }
    }
}

impl Scope {
    pub fn key(&self, kind: Kind, raw: &str) -> Key {
        let raw = match kind {
            Kind::Memory => raw.trim_start_matches(['#', 'r']).to_owned(),
            Kind::Timer | Kind::Flag | Kind::Attack => {
                raw.trim_start_matches(['#', 'a']).to_owned()
            }
            _ => raw.to_owned(),
        };
        let script = match kind {
            Kind::Effect | Kind::Region => WHOLE_GAME,
            _ => &self.script,
        };
        Key {
            game: self.game.clone(),
            script: script.to_owned(),
            function: matches!(kind, Kind::Local | Kind::State)
                .then(|| self.function.clone())
                .flatten(),
            kind,
            raw,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub key: Key,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    pub version: u32,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub key: Key,
    pub existing: String,
    pub incoming: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Merge {
    pub added: usize,
    pub conflicts: Vec<Conflict>,
}

impl Book {
    /// True if any rename applies to `(game, script)` — lets callers skip
    /// full-document rewriting when a script has no custom labels.
    pub fn has_script_entries(&self, game: &str, script: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.key.game == game && [script, WHOLE_GAME].contains(&e.key.script.as_str()))
    }

    pub fn name(&self, key: &Key) -> Option<&str> {
        self.entries
            .iter()
            .find(|e| e.key == *key)
            .map(|e| e.name.as_str())
    }

    pub fn set(&mut self, key: Key, name: &str) -> Result<()> {
        let name = name.trim();
        ensure!(
            name.chars().count() <= 64 && !name.chars().any(char::is_control),
            "Use up to 64 characters without control characters"
        );
        if matches!(
            key.kind,
            Kind::Local | Kind::Global | Kind::Function | Kind::StateGroup
        ) && !name.is_empty()
        {
            ensure!(
                identifier(name) && !keyword(name),
                "Use a Lua identifier: letters, digits and underscores, starting with a letter or underscore"
            );
        }
        if let Some(index) = self.entries.iter().position(|e| e.key == key) {
            if name.is_empty() {
                self.entries.remove(index);
            } else {
                self.entries[index].name = name.into();
            }
        } else if !name.is_empty() {
            self.entries.push(Entry {
                key,
                name: name.into(),
            });
        }
        self.entries.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1,
            "Unsupported labels version {}",
            self.version
        );
        let mut keys = BTreeSet::new();
        let mut checked = Book::default();
        for entry in &self.entries {
            ensure!(
                !entry.key.game.is_empty()
                    && !entry.key.script.is_empty()
                    && !entry.key.raw.is_empty(),
                "Incomplete symbol identity"
            );
            ensure!(
                entry.key.function.as_deref() != Some(""),
                "Symbol scoped to a function without a name"
            );
            ensure!(keys.insert(&entry.key), "Duplicate symbol identity");
            ensure!(!entry.name.trim().is_empty(), "Empty symbol name");
            checked.set(entry.key.clone(), &entry.name)?;
        }
        Ok(())
    }

    /// Keep local names on conflict; return the conflicting identities and both names.
    pub fn merge(&mut self, incoming: &Book) -> Result<Merge> {
        incoming.validate()?;
        let mut report = Merge::default();
        for entry in &incoming.entries {
            match self.name(&entry.key) {
                Some(existing) if existing != entry.name => report.conflicts.push(Conflict {
                    key: entry.key.clone(),
                    existing: existing.into(),
                    incoming: entry.name.clone(),
                }),
                Some(_) => {}
                None => {
                    self.set(entry.key.clone(), &entry.name)?;
                    report.added += 1;
                }
            }
        }
        Ok(report)
    }

    pub fn from_json(text: &str) -> Result<Self> {
        let book: Self = serde_json::from_str(text).context("Read symbol labels")?;
        book.validate()?;
        Ok(book)
    }

    pub fn to_json(&self) -> Result<String> {
        self.validate()?;
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_json(&text).with_context(|| format!("Read {}", path.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("Read {}", path.display())),
        }
    }

    /// Call on a worker; publish only a completely written and synced file.
    pub fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context("Labels directory is unavailable")?;
        std::fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(self.to_json()?.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(path)
            .with_context(|| format!("Write {}", path.display()))?;
        Ok(())
    }

    pub fn render(&self, scope: &Scope, text: &str) -> Rendered {
        self.render_symbols(text, symbols(scope, text), false)
    }

    /// Identifiers are substituted; numeric API arguments retain their value with a label annotation.
    pub fn render_lua(&self, scope: &Scope, text: &str) -> Rendered {
        self.render_symbols(text, symbols(scope, text), true)
    }

    /// Apply function-local names within named declarations and assigned function expressions.
    pub fn render_lua_scoped(&self, root: &Scope, text: &str, functions: &[Scope]) -> Rendered {
        let spans = function_spans(text, functions);
        let mut cuts = Vec::with_capacity(2 + spans.len() * 2);
        cuts.extend([0, text.len()]);
        for (range, _) in &spans {
            cuts.extend([range.start, range.end]);
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut occurrences = Vec::new();
        for range in cuts.windows(2) {
            let scope = spans
                .iter()
                .filter(|(span, _)| span.start <= range[0] && range[1] <= span.end)
                .min_by_key(|(span, _)| span.len())
                .map(|(_, scope)| scope)
                .unwrap_or(root);
            occurrences.extend(symbols(scope, &text[range[0]..range[1]]).into_iter().map(
                |mut symbol| {
                    symbol.span = symbol.span.start + range[0]..symbol.span.end + range[0];
                    symbol
                },
            ));
        }
        self.render_symbols(text, occurrences, true)
    }

    fn render_symbols(&self, text: &str, symbols: Vec<Symbol>, lua: bool) -> Rendered {
        let mut rendered = Rendered {
            text: String::new(),
            symbols: Vec::new(),
        };
        let mut end = 0;
        for symbol in symbols {
            rendered.text.push_str(&text[end..symbol.span.start]);
            let start = rendered.text.len();
            let raw = &text[symbol.span.clone()];
            match self.name(&symbol.key) {
                Some(name) if lua && raw.bytes().next().is_some_and(|b| b.is_ascii_digit()) => {
                    rendered.text.push_str(raw);
                    rendered
                        .text
                        .push_str(&format!(" --[=[{}]=]", name.replace("]=]", "] = ]")));
                }
                Some(name) if lua => rendered.text.push_str(&lua_identifier(name)),
                name => rendered.text.push_str(name.unwrap_or(raw)),
            }
            rendered.symbols.push(Symbol {
                key: symbol.key,
                span: start..rendered.text.len(),
            });
            end = symbol.span.end;
        }
        rendered.text.push_str(&text[end..]);
        rendered
    }
}

#[derive(Clone, Debug)]
pub struct Symbol {
    pub span: Range<usize>,
    pub key: Key,
}

pub struct Rendered {
    pub text: String,
    pub symbols: Vec<Symbol>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    Identifier,
    Number,
    Other,
}
struct Token {
    span: Range<usize>,
    kind: TokenKind,
}

fn keyword(text: &str) -> bool {
    matches!(
        text,
        "and"
            | "break"
            | "do"
            | "else"
            | "elseif"
            | "end"
            | "false"
            | "for"
            | "function"
            | "if"
            | "in"
            | "local"
            | "nil"
            | "not"
            | "or"
            | "repeat"
            | "return"
            | "then"
            | "true"
            | "until"
            | "while"
            | "goto"
    )
}

fn identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn lua_identifier(name: &str) -> String {
    let mut name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() || name.as_bytes()[0].is_ascii_digit() || keyword(&name) {
        name.insert(0, '_');
    }
    name
}

fn long_end(text: &str, start: usize) -> Option<usize> {
    let tail = text.get(start..)?.strip_prefix('[')?;
    let equals = tail.bytes().take_while(|b| *b == b'=').count();
    if tail.as_bytes().get(equals) != Some(&b'[') {
        return None;
    }
    let content = start + equals + 2;
    let close = format!("]{}]", "=".repeat(equals));
    Some(
        text[content..]
            .find(&close)
            .map_or(text.len(), |i| content + i + close.len()),
    )
}

fn tokens(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        if text[i..].starts_with("--") {
            i = long_end(text, i + 2)
                .unwrap_or_else(|| text[i..].find('\n').map_or(text.len(), |n| i + n));
            continue;
        }
        if let Some(end) = long_end(text, i) {
            i = end;
            continue;
        }
        if matches!(bytes[i], b'\'' | b'"') {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                } else if bytes[i] == quote {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        let kind = if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            TokenKind::Identifier
        } else if bytes[i].is_ascii_digit() {
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || bytes[i] == b'.'
                    || (matches!(bytes[i], b'+' | b'-')
                        && matches!(bytes[i - 1], b'e' | b'E' | b'p' | b'P')))
            {
                i += 1;
            }
            TokenKind::Number
        } else {
            i += text[i..].chars().next().expect("character").len_utf8();
            if bytes[start].is_ascii_whitespace() {
                continue;
            }
            TokenKind::Other
        };
        out.push(Token {
            span: start..i,
            kind,
        });
    }
    out
}

fn function_spans(text: &str, functions: &[Scope]) -> Vec<(Range<usize>, Scope)> {
    let tokens = tokens(text);
    let raw = |index: usize| &text[tokens[index].span.clone()];
    let mut spans = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if raw(index) != "function" {
            continue;
        }
        let Some(open) = (index + 1..tokens.len()).find(|next| raw(*next) == "(") else {
            continue;
        };
        let name = if open > index + 1 {
            (index + 1..open)
                .map(raw)
                .collect::<String>()
                .replace(':', ".")
        } else if index >= 2 && raw(index - 1) == "=" {
            let mut start = index - 2;
            while start >= 2
                && matches!(raw(start - 1), "." | ":")
                && tokens[start - 2].kind == TokenKind::Identifier
                && !keyword(raw(start - 2))
            {
                start -= 2;
            }
            (start..index - 1)
                .map(raw)
                .collect::<String>()
                .replace(':', ".")
        } else {
            continue;
        };
        let Some(scope) = functions
            .iter()
            .find(|scope| scope.function.as_deref() == Some(&name))
        else {
            continue;
        };
        let mut depth = 1;
        let mut end = None;
        for (next, _) in tokens.iter().enumerate().skip(index + 1) {
            match raw(next) {
                "function" | "if" | "do" | "repeat" => depth += 1,
                "end" | "until" => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(tokens[next].span.end);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(end) = end {
            let mut scope = scope.clone();
            for (next, parameter) in tokens.iter().enumerate().skip(open + 1) {
                if raw(next) == ")" {
                    break;
                }
                if parameter.kind == TokenKind::Identifier {
                    scope.locals.insert(raw(next).to_owned());
                }
            }
            spans.push((token.span.start..end, scope));
        }
    }
    spans
}

/// Symbol occurrences outside Lua strings and comments. Numeric IDs are only symbols in known contexts.
pub fn symbols(scope: &Scope, text: &str) -> Vec<Symbol> {
    let tokens = tokens(text);
    let raw = |index: usize| &text[tokens[index].span.clone()];
    // Locals declared in this text, on top of the scope's.
    let mut declared = BTreeSet::<&str>::new();
    for (i, token) in tokens.iter().enumerate() {
        if token.kind == TokenKind::Identifier && raw(i) == "local" {
            let mut j = i + 1;
            while j < tokens.len() && tokens[j].kind == TokenKind::Identifier {
                declared.insert(raw(j));
                j += 1;
                if j < tokens.len() && raw(j) == "," {
                    j += 1;
                } else {
                    break;
                }
            }
        }
    }
    let local = |value: &str| scope.locals.contains(value) || declared.contains(value);
    let mut out = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let value = raw(i);
        let kind = match token.kind {
            TokenKind::Identifier if keyword(value) => continue,
            TokenKind::Identifier
                if value
                    .strip_prefix('r')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) =>
            {
                Kind::Memory
            }
            TokenKind::Identifier if value.starts_with("StateGroup_") => Kind::StateGroup,
            TokenKind::Identifier if value.starts_with("GOAL_") => Kind::Goal,
            TokenKind::Identifier
                if value
                    .strip_prefix('a')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) =>
            {
                Kind::Attack
            }
            TokenKind::Identifier
                if scope.functions.contains(value)
                    && (!local(value) || scope.function.is_none()) =>
            {
                Kind::Function
            }
            TokenKind::Identifier if local(value) => {
                if scope.function.is_some() {
                    Kind::Local
                } else {
                    Kind::Global
                }
            }
            TokenKind::Identifier
                if value
                    .strip_prefix('f')
                    .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())) =>
            {
                Kind::Function
            }
            TokenKind::Identifier if tokens.get(i + 1).is_some_and(|_| raw(i + 1) == "(") => {
                Kind::Function
            }
            TokenKind::Identifier => Kind::Global,
            TokenKind::Number if i >= 2 && raw(i - 1) == "(" => match raw(i - 2) {
                "GetNumber" | "SetNumber" => Kind::Memory,
                "GetTimer" | "SetTimer" | "IsFinishTimer" => Kind::Timer,
                "GetEventFlag" | "SetEventFlag" | "GetEventFlagValue" | "f5900" => Kind::Flag,
                _ => continue,
            },
            TokenKind::Number if i >= 1 && raw(i - 1).eq_ignore_ascii_case("state") => Kind::State,
            TokenKind::Number if i >= 2 && raw(i - 1) == "effect" && raw(i - 2) == "special" => {
                Kind::Effect
            }
            TokenKind::Number if i >= 1 && raw(i - 1) == "region" => Kind::Region,
            TokenKind::Number if i >= 1 && raw(i - 1) == "#" => {
                if i >= 2 && raw(i - 2).eq_ignore_ascii_case("timer") {
                    Kind::Timer
                } else if i >= 2 && raw(i - 2).eq_ignore_ascii_case("flag") {
                    Kind::Flag
                } else {
                    Kind::Memory
                }
            }
            TokenKind::Number => {
                let mut depth = 0;
                let mut argument = 0;
                let mut call = None;
                for j in (0..i).rev() {
                    match raw(j) {
                        ")" => depth += 1,
                        "(" if depth > 0 => depth -= 1,
                        "(" => {
                            call = j.checked_sub(1);
                            break;
                        }
                        "," if depth == 0 => argument += 1,
                        _ => {}
                    }
                }
                let Some(call) = call else {
                    continue;
                };
                match raw(call) {
                    "AddSubGoal"
                        if argument == 2
                            && tokens.get(call + 2).is_some_and(|_| {
                                raw(call + 2).contains("Attack") || raw(call + 2).contains("Combo")
                            }) =>
                    {
                        Kind::Attack
                    }
                    "HasSpecialEffectId"
                    | "AddObserveSpecialEffectAttribute"
                    | "DeleteObserveSpecialEffectAttribute"
                        if argument == 1 =>
                    {
                        Kind::Effect
                    }
                    "GetSpecialEffectActivateInterruptId" if argument == 0 => Kind::Effect,
                    "IsInsideTargetRegion" if argument == 1 => Kind::Region,
                    "IsInsideMsbRegion" if argument == 3 => Kind::Region,
                    _ => continue,
                }
            }
            _ => continue,
        };
        // In words, a name stands for "special effect 12" as a whole.
        let words = match kind {
            _ if i > 0 && raw(i - 1) == "#" => 1,
            Kind::Effect if i > 1 && raw(i - 1) == "effect" => 2,
            Kind::Region if i > 0 && raw(i - 1) == "region" => 1,
            _ => 0,
        };
        let start = tokens[i - words].span.start;
        // Which are no symbols of their own then.
        while (out.last()).is_some_and(|symbol: &Symbol| symbol.span.start >= start) {
            out.pop();
        }
        out.push(Symbol {
            span: start..token.span.end,
            key: scope.key(kind, value),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scope(function: &str) -> Scope {
        Scope {
            game: "er".into(),
            script: "213000_battle.lua".into(),
            function: Some(function.into()),
            locals: BTreeSet::new(),
            functions: BTreeSet::new(),
        }
    }
    #[test]
    fn keys_are_portable_and_scope_only_local_symbols() {
        let a = scope("Activate");
        let b = scope("Act01");
        assert_eq!(a.key(Kind::Memory, "#0"), b.key(Kind::Memory, "r0"));
        assert_ne!(
            a.key(Kind::Local, "distance"),
            b.key(Kind::Local, "distance")
        );
        assert_eq!(
            a.key(Kind::Global, "Att3000_Dist_min"),
            b.key(Kind::Global, "Att3000_Dist_min")
        );
        let mut other = a.clone();
        other.script = "213005_battle.lua".into();
        assert_ne!(a.key(Kind::Memory, "0"), other.key(Kind::Memory, "0"));
    }
    #[test]
    fn an_effect_has_one_name_in_every_script_and_in_words() {
        let scope = scope("Activate");
        let mut book = Book::default();
        book.set(Key::effect("er", 18000), "Enraged").unwrap();
        assert!(book.has_script_entries("er", "other.lua"));
        assert!(!book.has_script_entries("ds3", "other.lua"));
        book.set(scope.key(Kind::Region, "12"), "the tower")
            .unwrap();
        book.validate().unwrap();
        let words = "When it has special effect 18000 and you are in region 12";
        assert_eq!(
            book.render(&scope, words).text,
            "When it has Enraged and you are in the tower"
        );
        let code = "ai:HasSpecialEffectId(TARGET_SELF, 18000) and ai:IsInsideTargetRegion(TARGET_SELF, 12)";
        assert_eq!(
            book.render_lua(&scope, code).text,
            "ai:HasSpecialEffectId(TARGET_SELF, 18000 --[=[Enraged]=]) and ai:IsInsideTargetRegion(TARGET_SELF, 12 --[=[the tower]=])"
        );
        assert_eq!(Key::effect("er", 5).describe(), "special effect 5");
    }

    #[test]
    fn persistence_and_conflicts_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("labels.json");
        let key = scope("Activate").key(Kind::Memory, "#0");
        let mut book = Book::default();
        book.set(key.clone(), "Combo counter").unwrap();
        book.save(&path).unwrap();
        assert_eq!(book, Book::load(&path).unwrap());
        let mut other = Book::default();
        other.set(key.clone(), "Other counter").unwrap();
        let report = book.merge(&other).unwrap();
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(report.added, 0);
        assert_eq!(book.name(&key), Some("Combo counter"));
        assert_eq!(
            book.merge(&Book::from_json(&book.to_json().unwrap()).unwrap())
                .unwrap()
                .added,
            0
        );
    }
    #[test]
    fn whole_script_local_rename_changes_only_its_matching_function_span() {
        let mut root = scope("main");
        root.function = None;
        let a = scope("Goal.Activate");
        let b = scope("Goal.Update");
        let mut book = Book::default();
        book.set(a.key(Kind::Local, "arg0"), "test_name").unwrap();
        let source = "local arg0 = 9\nGoal.Activate = function(arg0, arg1)\n if arg1 then do arg0 = arg0 + 1 end end\n local text = 'arg0 end function' -- arg0\n return arg0\nend\nfunction Goal.Update(arg0)\n return arg0\nend";
        let rendered = book.render_lua_scoped(&root, source, &[a.clone(), b]);
        assert_eq!(
            rendered.text,
            "local arg0 = 9\nGoal.Activate = function(test_name, arg1)\n if arg1 then do test_name = test_name + 1 end end\n local text = 'arg0 end function' -- arg0\n return test_name\nend\nfunction Goal.Update(arg0)\n return arg0\nend"
        );
        let renamed: Vec<_> = rendered
            .symbols
            .iter()
            .filter(|symbol| &rendered.text[symbol.span.clone()] == "test_name")
            .collect();
        assert_eq!(renamed.len(), 4);
        assert!(
            renamed
                .iter()
                .all(|symbol| symbol.key == a.key(Kind::Local, "arg0"))
        );
    }

    #[test]
    fn renamed_functions_keep_their_identity_in_callback_references() {
        let mut scope = scope("Activate");
        scope.functions.insert("Boss_Act01".into());
        let mut book = Book::default();
        book.set(scope.key(Kind::Function, "Boss_Act01"), "opening_slash")
            .unwrap();
        book.set(scope.key(Kind::Function, "f5900"), "shared_flag")
            .unwrap();
        assert_eq!(
            book.render_lua(
                &scope,
                "acts[1] = Boss_Act01; Boss_Act01(); local query = f5900"
            )
            .text,
            "acts[1] = opening_slash; opening_slash(); local query = shared_flag"
        );
        assert_eq!(
            book.render_lua(&scope, "local Boss_Act01 = 1; return Boss_Act01")
                .text,
            "local Boss_Act01 = 1; return Boss_Act01"
        );
    }

    #[test]
    fn script_locals_share_names_with_captured_uses_and_allow_function_shadowing() {
        let mut root = scope("Activate");
        root.function = None;
        let nested = scope("Act01");
        let mut book = Book::default();
        book.set(root.key(Kind::Global, "Att3000_Dist_min"), "close_range")
            .unwrap();
        assert_eq!(
            book.render_lua(&root, "local Att3000_Dist_min = 2").text,
            "local close_range = 2"
        );
        assert_eq!(
            book.render_lua(&nested, "return Att3000_Dist_min").text,
            "return close_range"
        );
        assert_eq!(
            book.render_lua(
                &nested,
                "local Att3000_Dist_min = 1; return Att3000_Dist_min"
            )
            .text,
            "local Att3000_Dist_min = 1; return Att3000_Dist_min"
        );
    }

    #[test]
    fn numeric_ids_keep_their_values_in_lua_and_support_human_labels() {
        let scope = scope("Activate");
        let mut book = Book::default();
        book.set(scope.key(Kind::Memory, "0"), "Combo counter")
            .unwrap();
        book.set(scope.key(Kind::Attack, "3000"), "Opening slash")
            .unwrap();
        assert_eq!(
            book.render(&scope, "AI memory #0").text,
            "AI memory Combo counter"
        );
        assert_eq!(
            book.render_lua(&scope, "ai:GetNumber(0)").text,
            "ai:GetNumber(0 --[=[Combo counter]=])"
        );
        assert_eq!(book.render_lua(&scope, "r0").text, "Combo_counter");
        let lua = "ai:AddSubGoal(GOAL_COMMON_AttackTunableSpin, 10, 3000, TARGET_ENE_0)";
        assert!(
            book.render_lua(&scope, lua)
                .text
                .contains("3000 --[=[Opening slash]=]")
        );
        assert_eq!(
            book.render_lua(&scope, "local value = 3000").text,
            "local value = 3000"
        );
    }

    #[test]
    fn substitution_preserves_strings_comments_numbers_and_identifier_boundaries() {
        let scope = scope("Activate");
        let source = "local distance = 1e-2\nlocal distance2 = distance\n-- distance\nx = 'distance' .. [=[distance]=]\n--[==[distance]==]\nx = \"escaped \\\"distance\"\nreturn distance + Att3000_Dist_min";
        let mut book = Book::default();
        book.set(scope.key(Kind::Local, "distance"), "range")
            .unwrap();
        book.set(scope.key(Kind::Global, "Att3000_Dist_min"), "close_range")
            .unwrap();
        let rendered = book.render(&scope, source);
        assert_eq!(
            rendered.text,
            "local range = 1e-2\nlocal distance2 = range\n-- distance\nx = 'distance' .. [=[distance]=]\n--[==[distance]==]\nx = \"escaped \\\"distance\"\nreturn range + close_range"
        );
        for symbol in rendered.symbols {
            assert!(rendered.text.is_char_boundary(symbol.span.start));
        }
    }
}
