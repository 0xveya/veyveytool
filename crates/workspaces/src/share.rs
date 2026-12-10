//! Compact, paste-friendly share codes for user data such as act names,
//! layouts and custom workspaces.
//!
//! A code looks like `vey1:<kind>:<payload>`, where the payload is JSON,
//! deflate-compressed and base64url encoded. Codes survive being pasted
//! through chat apps: surrounding whitespace and Markdown code fences are
//! ignored when decoding.

use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Serialize, de::DeserializeOwned};
use std::io::{Read, Write};

const PREFIX: &str = "vey1";
/// Discord's per-message character limit for regular accounts.
pub const DISCORD_LIMIT: usize = 2000;
/// Refuse to inflate payloads beyond this size.
const MAX_DECODED: u64 = 1 << 20;
/// Refuse codes longer than this before decoding anything (a full payload
/// compresses to far less).
pub const MAX_CODE: usize = 1 << 21;

pub fn encode<T: Serialize>(kind: &str, value: &T) -> Result<String> {
    let json = serde_json::to_vec(value)?;
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&json)?;
    let compressed = encoder.finish()?;
    Ok(format!(
        "{PREFIX}:{kind}:{}",
        URL_SAFE_NO_PAD.encode(compressed)
    ))
}

/// Strip whitespace and Markdown code fences that chat apps commonly add.
fn clean(text: &str) -> String {
    text.trim()
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim_matches('`')
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// The kind of a share code without decoding its payload.
pub fn kind(text: &str) -> Option<String> {
    let text = clean(text);
    let mut parts = text.splitn(3, ':');
    (parts.next()? == PREFIX).then_some(())?;
    parts.next().map(str::to_owned)
}

pub fn decode<T: DeserializeOwned>(kind: &str, text: &str) -> Result<T> {
    if text.len() > MAX_CODE * 2 {
        bail!("That is far too long to be a share code");
    }
    let text = clean(text);
    if text.len() > MAX_CODE {
        bail!("That is far too long to be a share code");
    }
    let mut parts = text.splitn(3, ':');
    if parts.next() != Some(PREFIX) {
        bail!("Not a veyveytool share code");
    }
    let found = parts.next().unwrap_or_default();
    if found != kind {
        bail!("This share code contains {found}, not {kind}");
    }
    let payload = URL_SAFE_NO_PAD
        .decode(parts.next().unwrap_or_default())
        .context("The share code is incomplete or damaged")?;
    let mut json = Vec::new();
    DeflateDecoder::new(payload.as_slice())
        .take(MAX_DECODED + 1)
        .read_to_end(&mut json)
        .context("The share code is incomplete or damaged")?;
    if json.len() as u64 > MAX_DECODED {
        bail!(
            "The share code unpacks to more than {} KB; refusing it",
            MAX_DECODED / 1024
        );
    }
    serde_json::from_slice(&json).context("The share code is from an incompatible version")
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
    fn round_trip_through_chat_formatting() {
        let value = vec![("a".to_string(), 1u32), ("b".to_string(), 2)];
        let code = encode("test", &value).unwrap();
        let pasted = format!("```\n{}\n {} \n```", &code[..10], &code[10..]);
        assert_eq!(kind(&pasted).as_deref(), Some("test"));
        let back: Vec<(String, u32)> = decode("test", &pasted).unwrap();
        assert_eq!(back, value);
        assert!(decode::<Vec<(String, u32)>>("other", &code).is_err());
        assert!(decode::<Vec<(String, u32)>>("test", "vey1:test:!!").is_err());
    }
    #[test]
    fn oversized_and_damaged_codes_are_refused_clearly() {
        // A payload that inflates past the limit is refused, not truncated.
        let big = "a".repeat((MAX_DECODED as usize) + 10);
        let code = encode("layout", &big).unwrap();
        let error = decode::<String>("layout", &code).unwrap_err().to_string();
        assert!(error.contains("unpacks to more than"), "{error}");
        let huge = format!("vey1:layout:{}", "A".repeat(MAX_CODE + 1));
        assert!(
            decode::<String>("layout", &huge)
                .unwrap_err()
                .to_string()
                .contains("too long")
        );
        assert!(decode::<String>("layout", "vey1:layout:!!!").is_err());
        let fine = encode("layout", &"ok".to_string()).unwrap();
        assert_eq!(
            decode::<String>("layout", &format!("```\n{fine}\n```")).unwrap(),
            "ok"
        );
    }
}
