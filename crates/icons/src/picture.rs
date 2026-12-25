use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Which picture it is. It's made of letters, digits and a dash only, so it's
/// safe in a file name or an address.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PictureId(String);

/// How the id of someone's own picture starts; its content comes after it.
const OWN: &str = "own-";

impl PictureId {
    /// The id of an emote as 7TV writes it now, or with the 24 digits it had
    /// before.
    pub fn emote(text: &str) -> Option<Self> {
        match text.len() {
            26 if text.bytes().all(|b| b.is_ascii_alphanumeric()) => {
                Some(Self(text.to_ascii_uppercase()))
            }
            24 if text.bytes().all(|b| b.is_ascii_hexdigit()) => {
                Some(Self(text.to_ascii_lowercase()))
            }
            _ => None,
        }
    }

    /// The id of a file with this in it.
    pub fn own(file: &[u8]) -> Self {
        let digest = Sha256::digest(file);
        let digits: String = (digest.iter().take(16))
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self(format!("{OWN}{digits}"))
    }

    /// Whether 7TV has it, so it can be downloaded again.
    pub fn is_emote(&self) -> bool {
        !self.0.starts_with(OWN)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for PictureId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let is_own = text.strip_prefix(OWN).is_some_and(|digits| {
            digits.len() == 32 && digits.bytes().all(|b| b.is_ascii_hexdigit())
        });
        if is_own {
            return Ok(Self(text));
        }
        Self::emote(&text).ok_or("not the id of a picture")
    }
}

impl From<PictureId> for String {
    fn from(id: PictureId) -> Self {
        id.0
    }
}

#[cfg(test)]
mod tests {
    use super::PictureId;

    #[test]
    fn ids_hold_nothing_a_path_could_use() {
        assert!(PictureId::emote("../../../../etc/passwd1234").is_none());
        assert!(PictureId::emote(&"é".repeat(13)).is_none());
        for text in ["../x", "own-../../../../../../../../etc/passwd", "own-12"] {
            assert!(PictureId::try_from(text.to_owned()).is_err(), "{text}");
        }
        let own = PictureId::own(b"a picture");
        assert!(!own.is_emote());
        assert_eq!(PictureId::try_from(own.as_str().to_owned()), Ok(own));
    }

    #[test]
    fn an_id_is_the_same_however_it_is_written() {
        let id = PictureId::emote("01f6mq33fg000ffj97zb8mwv52").unwrap();
        assert_eq!(id.as_str(), "01F6MQ33FG000FFJ97ZB8MWV52");
        assert!(id.is_emote());
        assert!(
            PictureId::emote("60AE7316F7C927FAD14E6CA2")
                .unwrap()
                .as_str()
                == "60ae7316f7c927fad14e6ca2"
        );
    }
}
