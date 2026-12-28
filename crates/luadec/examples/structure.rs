//! Compare the text of compiled scripts with the Lua they were written in:
//! `structure <compiled.lua> <source.lua> [<compiled> <source>]...`. The
//! source is read as Shift-JIS, as the games have it.
//!
//! Nothing is compiled. A function counts as the same version when it has the
//! same numbers and the same names that aren't variables, as often as the
//! source. Then the order of all of those, of the operators and of every word
//! of Lua has to be the same too.
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

const WORDS: [&str; 21] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

#[derive(Default)]
struct Function {
    name: String,
    tokens: Vec<String>,
    /// How many of its blocks are open.
    open: usize,
    deepest: usize,
}

impl Function {
    /// The numbers and names in it, whatever their order.
    fn content(&self) -> Vec<&str> {
        let is_content = |token: &&str| {
            token.starts_with(|c: char| c.is_alphanumeric() || c == '_') && !WORDS.contains(token)
        };
        let mut content: Vec<&str> = self.tokens.iter().map(String::as_str).collect();
        content.retain(is_content);
        content.sort_unstable();
        content
    }
}

/// The bytes of each token of `text`, without comments.
fn tokens(text: &[u8], shift_jis: bool) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    let past = |from: usize, end: &[u8]| {
        (text[from..].windows(end.len()))
            .position(|window| window == end)
            .map_or(text.len(), |found| from + found + end.len())
    };
    while let Some(&byte) = text.get(at) {
        let start = at;
        let rest = &text[at..];
        if rest.starts_with(b"--[[") {
            at = past(at, b"]]");
            continue;
        } else if rest.starts_with(b"--") {
            at = past(at, b"\n");
            continue;
        } else if byte.is_ascii_whitespace() {
            at += 1;
            continue;
        } else if rest.starts_with(b"[[") {
            at = past(at, b"]]");
        } else if byte == b'"' || byte == b'\'' {
            at += 1;
            while let Some(&next) = text.get(at) {
                at += match next {
                    b'\\' => 2,
                    // The second half of a character may look like a quote's.
                    0x81..=0x9F | 0xE0..=0xFC if shift_jis => 2,
                    _ => 1,
                };
                if next == byte {
                    break;
                }
            }
            at = at.min(text.len());
        } else if byte.is_ascii_digit() || byte == b'.' && matches!(rest.get(1), Some(b'0'..=b'9'))
        {
            let end = rest
                .iter()
                .position(|b| !b.is_ascii_alphanumeric() && *b != b'.');
            at += end.unwrap_or(rest.len());
        } else if byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80 {
            let is_name = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_' || *b >= 0x80;
            at += rest.iter().position(|b| !is_name(b)).unwrap_or(rest.len());
        } else {
            let long: [&[u8]; 6] = [b"...", b"==", b"~=", b"<=", b">=", b".."];
            at += (long.iter().find(|op| rest.starts_with(op))).map_or(1, |op| op.len());
        }
        found.push(start..at);
    }
    found
}

/// Every function of `text`, the script itself first.
fn functions(text: &[u8], shift_jis: bool) -> Vec<Function> {
    let tokens: Vec<_> = (tokens(text, shift_jis).into_iter())
        .map(|span| String::from_utf8_lossy(&text[span]).into_owned())
        .collect();
    let mut all = vec![Function::default()];
    let mut inside = vec![0];
    // Names of variables, which a compiled script may not have.
    let mut variables: HashSet<&str> = HashSet::new();
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        let current = inside[inside.len() - 1];
        at += 1;
        match token.as_str() {
            "function" => {
                let name: String = tokens[at..].iter().take_while(|token| *token != "(").fold(
                    String::new(),
                    |name, token| {
                        at += 1;
                        name + token
                    },
                );
                while let Some(token) = tokens.get(at).filter(|token| *token != ")") {
                    variables.insert(token);
                    at += 1;
                }
                at += 1;
                all[current].tokens.push("function".into());
                inside.push(all.len());
                all.push(Function {
                    name,
                    ..Function::default()
                });
                continue;
            }
            "local" | "for" => {
                let names = tokens[at..].iter().step_by(2);
                for (index, name) in names.enumerate() {
                    if name != "function" {
                        variables.insert(name);
                    }
                    if tokens
                        .get(at + index * 2 + 1)
                        .is_none_or(|token| token != ",")
                    {
                        break;
                    }
                }
            }
            "if" | "do" | "repeat" => {
                all[current].open += 1;
                all[current].deepest = all[current].deepest.max(all[current].open);
            }
            "end" | "until" if all[current].open > 0 => all[current].open -= 1,
            "end" => {
                if inside.len() > 1 {
                    inside.pop();
                }
                continue;
            }
            _ => {}
        }
        let is_field = at > 1 && matches!(tokens[at - 2].as_str(), "." | ":");
        let token = match token.as_bytes()[0] {
            b'"' | b'\'' | b'[' if token.len() > 1 => "\"\"".into(),
            // Where these stand differs without a difference.
            b'(' | b')' | b';' | b',' => continue,
            _ if variables.contains(token.as_str()) && !is_field => "$".into(),
            _ => match token.parse::<f64>() {
                Ok(number) => number.to_string(),
                Err(_) => token.clone(),
            },
        };
        all[current].tokens.push(token);
    }
    all
}

fn main() -> anyhow::Result<()> {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        !paths.is_empty() && paths.len().is_multiple_of(2),
        "usage: structure <compiled.lua> <source.lua>..."
    );
    let (mut total, mut same, mut other, mut deeper) = (0, 0, 0, 0);
    let mut words: BTreeMap<&str, i64> = BTreeMap::new();
    for pair in paths.chunks(2) {
        let script = veyveytool_luadec::lua::read(&std::fs::read(&pair[0])?)?;
        let read = functions(script.whole().text.as_bytes(), false);
        let written = functions(&std::fs::read(&pair[1])?, true);
        let mut left: Vec<&Function> = written.iter().skip(1).collect();
        for function in read.iter().skip(1) {
            total += 1;
            // The same name can come more than once.
            let version = (left.iter())
                .position(|source| {
                    source.name == function.name && source.content() == function.content()
                })
                .map(|at| left.remove(at));
            let Some(source) = version else {
                other += 1;
                println!("{}: {}: another version", pair[0], function.name);
                continue;
            };
            deeper += usize::from(function.deepest > source.deepest);
            if function.tokens == source.tokens {
                same += 1;
                continue;
            }
            println!(
                "{}: {}: written differently, {} deep instead of {}",
                pair[0], function.name, function.deepest, source.deepest
            );
            for (tokens, one) in [(&function.tokens, 1), (&source.tokens, -1)] {
                for token in tokens {
                    if let Some(word) = WORDS.iter().find(|word| *word == token) {
                        *words.entry(word).or_default() += one;
                    }
                }
            }
        }
    }
    words.retain(|_, count| *count != 0);
    println!(
        "{total} functions: {same} with the same structure, {} written differently, \
         {deeper} nested deeper, {other} of another version",
        total - same - other
    );
    println!("more or fewer words than in the source: {words:?}");
    Ok(())
}
