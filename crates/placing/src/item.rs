use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Something in a group.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(from = "String", into = "String")]
#[schemars(with = "String")]
pub enum Item {
    /// A control, by its id.
    Control(String),
    Heading(String),
    Space,
}

const HEADING: &str = "#";
const SPACE: &str = "---";

impl Item {
    pub fn control(&self) -> Option<&str> {
        match self {
            Self::Control(id) => Some(id),
            Self::Heading(_) | Self::Space => None,
        }
    }
}

impl From<String> for Item {
    fn from(text: String) -> Self {
        if text.trim() == SPACE {
            return Self::Space;
        }
        match text.strip_prefix(HEADING) {
            Some(heading) => Self::Heading(heading.trim().to_owned()),
            None => Self::Control(text),
        }
    }
}

impl From<Item> for String {
    fn from(item: Item) -> Self {
        match item {
            Item::Control(id) => id,
            Item::Heading(text) => format!("{HEADING} {text}"),
            Item::Space => SPACE.into(),
        }
    }
}
