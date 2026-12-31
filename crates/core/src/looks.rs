//! How the controls on the pages look, in `looks.toml`.
use crate::{config, share};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
pub use veyveytool_looks::*;

pub const FILE: &str = "looks.toml";

/// What a shared look is called in its code.
const KIND: &str = "look";

#[derive(Serialize)]
struct Shared<'a> {
    name: &'a str,
    look: Look,
}

#[derive(Deserialize)]
struct Received {
    name: String,
    /// A later version may say more than this one knows.
    #[serde(default)]
    look: Map<String, Value>,
}

/// What this version knows of a look, and the usual for the rest.
fn known(look: Map<String, Value>) -> Look {
    let look = look.into_iter().filter(|(key, value)| {
        let alone = Map::from_iter([(key.clone(), value.clone())]);
        serde_json::from_value::<Look>(alone.into()).is_ok()
    });
    serde_json::from_value(Map::from_iter(look).into()).unwrap_or_default()
}

pub fn load() -> Result<Looks> {
    config::load(FILE)
}

pub fn save(looks: &Looks) -> Result<()> {
    config::save(FILE, looks)
}

/// A look as text to pass on.
pub fn export(name: &str, look: Look) -> Result<String> {
    share::encode(KIND, &Shared { name, look })
}

/// Adds a look somebody passed on and returns its name.
pub fn import(looks: &mut Looks, code: &str) -> Result<String> {
    let Received { name, look } = share::decode(KIND, code)?;
    let name = name.chars().filter(|letter| !letter.is_control());
    let name: String = name.take(NAME_LENGTH).collect();
    Ok(looks.add(&name, known(look)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_can_be_passed_on() {
        let look = Look {
            columns: 3,
            ..Look::default()
        };
        let code = export("Mine", look).unwrap();
        let mut looks = Looks::default();
        assert_eq!(import(&mut looks, &code).unwrap(), "Mine");
        assert_eq!(import(&mut looks, &code).unwrap(), "Mine 2");
        assert_eq!(looks.get("mine 2"), Some(look));
        assert!(import(&mut looks, "nonsense").is_err());
    }

    #[test]
    fn a_look_of_a_later_version_keeps_what_is_known() {
        let look = serde_json::json!({
            "switch": "left", "press": "lever", "sparkles": 9, "height": 9000,
        });
        let code = share::encode(KIND, &serde_json::json!({ "name": "New\n", "look": look }));
        let mut looks = Looks::default();
        assert_eq!(import(&mut looks, &code.unwrap()).unwrap(), "New");
        let expected = Look {
            switch: Switch::Left,
            height: 60,
            ..Look::default()
        };
        assert_eq!(looks.get("New"), Some(expected));
    }
}
