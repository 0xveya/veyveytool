//! Values that go from what a command is set to now, for hotkeys: `up 0.25`,
//! `down 0.25`, and `1 or 2`, which switches between the two.
use {
    anyhow::{Context as _, Result, ensure},
    std::str::FromStr,
    veyveytool_games::{Command, ValCmd},
};

/// What the fields for a value tell about them.
pub const HINT: &str = "\"up 0.25\" and \"down 0.25\" change it, \"1 or 2\" switches between them";

/// Whether the command is set to a number.
pub fn takes_number(command: &Command) -> bool {
    match command {
        Command::Value(value) => !matches!(value, ValCmd::ActArray(_) | ValCmd::Phase(_)),
        Command::Stat(_) | Command::Option(_) => true,
        Command::Unit(_) | Command::Toggle(_) => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    By(f64),
    Between(f64, f64),
}

impl Step {
    /// `None` if it's a value like any other.
    pub fn parse(value: &str) -> Result<Option<Self>> {
        let value = value.trim().to_lowercase();
        if let Some((first, second)) = value.split_once(" or ") {
            return Ok(Some(Self::Between(number(first)?, number(second)?)));
        }
        let by = |word| value.strip_prefix(word).map(number).transpose();
        if let Some(by) = by("up ")? {
            return Ok(Some(Self::By(by)));
        }
        Ok(by("down ")?.map(|by| Self::By(-by)))
    }

    /// The value after this, from the one it has now.
    pub fn from(self, now: &str) -> Result<String> {
        let number = now.parse::<f64>();
        if let (Self::Between(first, _), Err(_)) = (self, &number) {
            // Off, for example.
            return Ok(first.to_string());
        }
        let now = number.with_context(|| format!("{now} can't go up or down"))?;
        let next = match self {
            Self::By(by) if by < 0. => (now + by).max(now.min(0.)),
            Self::By(by) => now + by,
            Self::Between(first, second) if (now - first).abs() < 0.001 => second,
            Self::Between(first, _) => first,
        };
        // Adding 0.1 again and again leaves a tail of digits.
        Ok(((next * 10_000.).round() / 10_000.).to_string())
    }

    /// The numbers it names, to check that the command takes them.
    pub fn numbers(self) -> impl Iterator<Item = String> {
        let (first, second) = match self {
            Self::By(by) => (by.abs(), None),
            Self::Between(first, second) => (first, Some(second)),
        };
        std::iter::once(first).chain(second).map(|n| n.to_string())
    }
}

fn number(text: &str) -> Result<f64> {
    let number =
        f64::from_str(text.trim()).with_context(|| format!("{:?} isn't a number", text.trim()))?;
    ensure!(number.is_finite(), "Enter a finite number");
    Ok(number)
}

#[cfg(test)]
mod tests {
    use super::Step;

    fn after(step: &str, now: &str) -> String {
        Step::parse(step).unwrap().unwrap().from(now).unwrap()
    }

    #[test]
    fn steps_go_from_the_value_it_has() {
        assert_eq!(after("up 0.25", "1"), "1.25");
        assert_eq!(after("Down 0.25", "1"), "0.75");
        assert_eq!(after("up 0.1", "1.1"), "1.2");
        assert_eq!(after("up 5", "10"), "15");
    }

    #[test]
    fn going_down_stops_at_nothing() {
        assert_eq!(after("down 0.5", "0.25"), "0");
        assert_eq!(after("down 1", "-3"), "-3");
    }

    #[test]
    fn two_values_take_turns() {
        assert_eq!(after("1 or 2", "1"), "2");
        assert_eq!(after("1 or 2", "2"), "1");
        // Anything else goes back to the first.
        assert_eq!(after("1 or 2", "0.5"), "1");
        assert_eq!(after("60 or 30", "Off"), "60");
    }

    #[test]
    fn other_values_are_left_alone() {
        for value in ["1.5", "-2", "off", "toggle", "3 4 5", ""] {
            assert_eq!(Step::parse(value).unwrap(), None, "{value}");
        }
        for value in ["up a lot", "1 or", "1 or x", "down inf"] {
            assert!(
                Step::parse(value).is_err() || Step::parse(value).unwrap().is_none(),
                "{value}"
            );
        }
    }
}
