#![doc = include_str!("../README.md")]
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::io::{Read, Write};

/// Discord's per-message character limit for regular accounts.
pub const DISCORD_LIMIT: usize = 2000;

/// `prefix`, which says what this is and in which version, before the data.
///
/// Chats turn `:run:` into an emoji and hide the `_` around a word, so a
/// prefix ends in `-`, and `+` stands for the `_` of base64url.
pub fn encode(prefix: &str, value: &impl Serialize) -> Result<String> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&serde_json::to_vec(value)?)?;
    let payload = URL_SAFE_NO_PAD.encode(encoder.finish()?);
    Ok(format!("{prefix}{}", payload.replace('_', "+")))
}

/// A pasted code of at most `longest` bytes, without what chats put in and
/// around it: whitespace and Markdown code fences.
pub fn clean(text: &str, longest: usize) -> Result<String> {
    // Twice as much for the whitespace, before going through all of it.
    let too_long = "That is far too long to be a share code";
    ensure!(text.len() <= longest * 2, too_long);
    let code: String = text
        .trim()
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim_matches('`')
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    ensure!(code.len() <= longest, too_long);
    Ok(code)
}

/// The JSON in a code whose prefix was cut off, also in one from before `+`
/// stood for `_`. Refuses to unpack more than
/// `largest` bytes.
pub fn decode(payload: &str, largest: u64) -> Result<Vec<u8>> {
    const DAMAGED: &str = "The share code is incomplete or damaged";
    let payload = URL_SAFE_NO_PAD
        .decode(payload.replace('+', "_"))
        .context(DAMAGED)?;
    let mut json = Vec::new();
    DeflateDecoder::new(payload.as_slice())
        .take(largest + 1)
        .read_to_end(&mut json)
        .context(DAMAGED)?;
    ensure!(
        json.len() as u64 <= largest,
        "The share code unpacks to more than {} KB; refusing it",
        largest / 1024
    );
    Ok(json)
}

/// What this version knows of something from another one, and the usual for
/// the rest. Each field is looked at alone.
pub fn known<T: DeserializeOwned + Default>(fields: &Map<String, Value>) -> T {
    let is_known = |(key, value): &(&String, &Value)| {
        let alone = Map::from_iter([((*key).clone(), (*value).clone())]);
        serde_json::from_value::<T>(alone.into()).is_ok()
    };
    let known = fields.iter().filter(is_known);
    let known = Map::from_iter(known.map(|(key, value)| (key.clone(), value.clone())));
    serde_json::from_value(known.into()).unwrap_or_default()
}

/// A name in something from elsewhere: on one line, and not too long.
pub fn clean_name(name: &str, longest: usize) -> String {
    let name = name.trim().chars().filter(|letter| !letter.is_control());
    let name: String = name.take(longest).collect();
    name.trim_end().to_owned()
}

/// Describe a code's length relative to Discord's message limit.
pub fn size_note(code: &str) -> String {
    let length = code.chars().count();
    if length <= DISCORD_LIMIT {
        format!("{length} characters, fits in one Discord message")
    } else {
        format!(
            "{length} characters, longer than Discord's {DISCORD_LIMIT}-character limit; share it as a file"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_comes_back_from_a_chat() {
        let code = encode("x1-", &[1, 2, 3]).unwrap();
        let pasted = format!("```\n{}\n  {}\n```", &code[..5], &code[5..]);
        let cleaned = clean(&pasted, 100).unwrap();
        assert_eq!(cleaned, code);
        let payload = cleaned.strip_prefix("x1-").unwrap();
        assert_eq!(decode(payload, 100).unwrap(), b"[1,2,3]");
    }

    #[test]
    fn no_chat_changes_a_code() {
        let all: Vec<u32> = (0..500).map(|n| n * n * 7919).collect();
        let code = encode("x1-", &all).unwrap();
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-+".contains(c);
        assert!(code.chars().all(is_plain), "{code}");
        let (payload, json) = (&code[3..], serde_json::to_vec(&all).unwrap());
        assert!(payload.contains('+'));
        assert_eq!(decode(payload, 10_000).unwrap(), json);
        let before = payload.replace('+', "_");
        assert_eq!(decode(&before, 10_000).unwrap(), json);
    }

    #[test]
    fn limits_hold_exactly() {
        assert!(clean("abcd", 4).is_ok());
        assert!(clean("abcde", 4).is_err());
        assert!(clean(&" ".repeat(9), 4).is_err());
        let code = encode("", &"a".repeat(98)).unwrap();
        assert_eq!(decode(&code, 100).unwrap().len(), 100);
        assert!(decode(&code, 99).is_err());
        assert!(decode(&code[..code.len() / 2], 100).is_err());
        assert!(decode("!!", 100).is_err());
    }
}
