//! Compact, paste-friendly share codes for user data such as act names,
//! layouts and custom workspaces.
//!
//! A code looks like `vey1-<kind>-<payload>`, where the payload is JSON,
//! deflate-compressed and base64url encoded. Codes survive being pasted
//! through chat apps: surrounding whitespace and Markdown code fences are
//! ignored when decoding. Before 0.7.16 there was a `:` for each `-`.

use anyhow::{Context, Result, bail, ensure};
use serde::{Serialize, de::DeserializeOwned};
pub use veyveytool_share_code::{DISCORD_LIMIT, clean_name, known, size_note};

const PREFIX: &str = "vey1";
const BETWEEN: [char; 2] = ['-', ':'];
/// Refuse to inflate payloads beyond this size.
pub const MAX_DECODED: u64 = 1 << 20;
/// Refuse codes longer than this before decoding anything (a full payload
/// compresses to far less).
pub const MAX_CODE: usize = 1 << 21;

pub fn encode<T: Serialize>(kind: &str, value: &T) -> Result<String> {
    veyveytool_share_code::encode(&format!("{PREFIX}-{kind}-"), value)
}

/// The kind of a share code without decoding its payload.
pub fn kind(text: &str) -> Option<String> {
    let text = veyveytool_share_code::clean(text, MAX_CODE).ok()?;
    let mut parts = text.splitn(3, BETWEEN);
    (parts.next()? == PREFIX).then_some(())?;
    parts.next().map(str::to_owned)
}

pub fn decode<T: DeserializeOwned>(kind: &str, text: &str) -> Result<T> {
    let text = veyveytool_share_code::clean(text, MAX_CODE)?;
    let mut parts = text.splitn(3, BETWEEN);
    ensure!(parts.next() == Some(PREFIX), "Not a veyveytool share code");
    let found = parts.next().unwrap_or_default();
    if found != kind {
        bail!("This share code contains {found}, not {kind}");
    }
    let json = veyveytool_share_code::decode(parts.next().unwrap_or_default(), MAX_DECODED)?;
    serde_json::from_slice(&json).context("The share code is from an incompatible version")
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
        let before = code.replacen('-', ":", 2);
        assert!(before.starts_with("vey1:test:"));
        let back: Vec<(String, u32)> = decode("test", &before).unwrap();
        assert_eq!(back, value);
        assert!(decode::<Vec<(String, u32)>>("other", &code).is_err());
        assert!(decode::<Vec<(String, u32)>>("test", "vey1-test-!!").is_err());
    }
    #[test]
    fn oversized_and_damaged_codes_are_refused_clearly() {
        // A payload that inflates past the limit is refused, not truncated.
        let big = "a".repeat((MAX_DECODED as usize) + 10);
        let code = encode("layout", &big).unwrap();
        let error = decode::<String>("layout", &code).unwrap_err().to_string();
        assert!(error.contains("unpacks to more than"), "{error}");
        let huge = format!("vey1-layout-{}", "A".repeat(MAX_CODE + 1));
        assert!(
            decode::<String>("layout", &huge)
                .unwrap_err()
                .to_string()
                .contains("too long")
        );
        assert!(decode::<String>("layout", "vey1-layout-!!!").is_err());
        let fine = encode("layout", &"ok".to_string()).unwrap();
        assert_eq!(
            decode::<String>("layout", &format!("```\n{fine}\n```")).unwrap(),
            "ok"
        );
    }
}
