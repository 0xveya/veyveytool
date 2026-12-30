use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;

/// `0xrrggbb`, kept as `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const BLACK: Self = Self(0);
    pub const WHITE: Self = Self(0xff_ffff);

    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.trim().trim_start_matches('#');
        (hex.len() == 6 && hex.is_ascii())
            .then(|| u32::from_str_radix(hex, 16).ok())
            .flatten()
            .map(Self)
    }

    fn channels(self) -> [f32; 3] {
        let [_, channels @ ..] = self.0.to_be_bytes();
        channels.map(|channel| f32::from(channel) / 255.)
    }

    /// `share` of `other` in this one, from 0 to 1.
    pub fn mix(self, other: Self, share: f32) -> Self {
        let (from, to) = (self.channels(), other.channels());
        let [r, g, b] = std::array::from_fn(|channel| {
            let mixed = from[channel] + (to[channel] - from[channel]) * share.clamp(0., 1.);
            (mixed * 255.).round() as u8
        });
        Self(u32::from_be_bytes([0, r, g, b]))
    }

    /// How bright it looks, from 0 to 1, as WCAG has it.
    pub fn brightness(self) -> f32 {
        let [r, g, b] = self.channels().map(|channel| {
            if channel <= 0.040_45 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// Whether dark text is on it.
    pub fn is_light(self) -> bool {
        self.contrast(Self::BLACK) > self.contrast(Self::WHITE)
    }

    /// From 1 for the same brightness to 21 for black on white.
    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.brightness() + 0.05, other.brightness() + 0.05);
        a.max(b) / a.min(b)
    }

    /// The closest color with at least this contrast to `back`, if any has it.
    pub fn readable_on(self, back: Self, least: f32) -> Self {
        let goal = if back.is_light() {
            Self::BLACK
        } else {
            Self::WHITE
        };
        let steps = (0..=20u8).map(|step| self.mix(goal, f32::from(step) / 20.));
        let mut readable = steps.filter(|color| color.contrast(back) >= least);
        readable.next().unwrap_or(goal)
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "#{:06x}", self.0 & 0xff_ffff)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        Self::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("{text:?} isn't #rrggbb")))
    }
}

impl JsonSchema for Color {
    fn schema_name() -> Cow<'static, str> {
        "Color".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "string", "format": "color", "description": "`#rrggbb`" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_hex() {
        assert_eq!(Color::parse(" #0102fF "), Some(Color(0x01_02ff)));
        assert_eq!(Color(0x01_02ff).to_string(), "#0102ff");
        assert_eq!(Color::parse("#12345"), None);
        assert_eq!(Color::parse("ZZZZZZ"), None);
    }

    #[test]
    fn contrast_is_what_others_measure() {
        assert!((Color::BLACK.contrast(Color::WHITE) - 21.).abs() < 0.01);
        // The well-known gray that just passes on white.
        assert!((Color(0x76_7676).contrast(Color::WHITE) - 4.54).abs() < 0.01);
    }

    #[test]
    fn becomes_readable_only_as_far_as_needed() {
        let pink = Color(0xf6_9ac0);
        assert_eq!(pink.readable_on(Color(0x09_090b), 4.5), pink);
        let dark = pink.readable_on(Color::WHITE, 4.5);
        assert!((4.5..5.5).contains(&dark.contrast(Color::WHITE)), "{dark}");
    }
}
