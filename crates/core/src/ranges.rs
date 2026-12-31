//! How far a number usefully goes, where that's known. A slider needs it, and
//! typing a number can still go past it.
use veyveytool_games::Command;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub least: f32,
    pub most: f32,
    /// What it goes up and down by.
    pub step: f32,
}

const fn range(least: f32, most: f32, step: f32) -> Range {
    Range { least, most, step }
}

const STAT: Range = range(1., 99., 1.);

/// By the names of the commands, which are the same in every game.
const KNOWN: &[(&str, Range)] = &[
    ("Animation Speed", range(0., 3., 0.05)),
    ("Game Speed", range(0., 3., 0.05)),
    ("Speed", range(0., 3., 0.05)),
    ("Target Speed", range(0., 3., 0.05)),
    ("No Clip Speed", range(0.25, 5., 0.25)),
    ("Brightness", range(0., 3., 0.05)),
    ("Health %", range(0., 100., 1.)),
    ("Fps Cap", range(30., 240., 1.)),
    ("Clear Count", range(0., 7., 1.)),
    ("New Game", range(0., 7., 1.)),
    ("New Game Cycle", range(0., 7., 1.)),
    ("Humanity", range(0., 99., 1.)),
    ("Insight", range(0., 99., 1.)),
    ("Collision Draw Mode", range(0., 5., 1.)),
    // The upgrades of the DLC.
    ("Scadutree Blessing", range(0., 20., 1.)),
    ("Revered Spirit Ash", range(0., 10., 1.)),
];

fn is_name(name: &str, known: &str) -> bool {
    name.eq_ignore_ascii_case(known)
}

/// The range of the command that's called `name`.
pub fn of(command: &Command, name: &str) -> Option<Range> {
    let known = KNOWN.iter().find(|(known, _)| is_name(name, known));
    match command {
        Command::Toggle(_) | Command::Unit(_) => None,
        Command::Stat(_) => Some(known.map_or(STAT, |(_, range)| *range)),
        Command::Value(_) | Command::Option(_) => known.map(|(_, range)| *range),
    }
}

/// What − and + change a number by that has no range.
pub fn step(command: &Command, name: &str) -> Option<f32> {
    if let Some(range) = of(command, name) {
        return Some(range.step);
    }
    const STEPS: [(&str, f32); 9] = [
        ("Health", 100.),
        ("HP", 100.),
        ("Max HP", 100.),
        ("FP", 10.),
        ("Stamina", 10.),
        ("Souls", 1000.),
        ("Runes", 1000.),
        ("Blood Echoes", 1000.),
        ("Targeting View Distance", 5.),
    ];
    let name = name.strip_prefix("Target ").unwrap_or(name);
    let step = STEPS.iter().find(|(known, _)| is_name(name, known));
    step.map(|(_, step)| *step)
}

impl Range {
    /// From nothing to the most a gauge holds.
    pub fn up_to(most: f32) -> Self {
        range(0., most.max(1.), 1.)
    }

    /// `value` as it's set, without the digits sums of tenths leave.
    pub fn text(value: f32) -> String {
        ((f64::from(value) * 1000.).round() / 1000.).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog, custom, domain::Section, step::takes_number};

    fn numbers() -> Vec<(String, String, &'static Command)> {
        (custom::GAMES.into_iter())
            .flat_map(|game| Section::ALL.map(|section| (game, section)))
            .filter(|(_, section)| *section != Section::AttachOptions)
            .flat_map(|(game, section)| {
                let controls = catalog::controls(game, section).iter();
                let numbers = controls.filter(|command| takes_number(command));
                numbers.map(move |command| (game.to_string(), command.to_string(), command))
            })
            .collect()
    }

    #[test]
    fn every_known_range_is_of_a_command() {
        let numbers = numbers();
        for (known, range) in KNOWN {
            assert!(
                numbers.iter().any(|(_, name, _)| is_name(name, known)),
                "{known}"
            );
            assert!(range.least < range.most && range.step > 0.);
        }
    }

    #[test]
    fn ids_of_effects_and_places_have_no_buttons_to_step() {
        let without: std::collections::BTreeSet<_> = (numbers().into_iter())
            .filter(|(_, name, command)| step(command, name).is_none())
            .map(|(_, name, _)| name)
            .collect();
        for name in ["Apply Effect", "Repeat Action", "Warp"] {
            assert!(without.iter().any(|other| is_name(other, name)), "{name}");
        }
        for (game, name, command) in numbers() {
            if matches!(command, Command::Stat(_)) {
                assert!(of(command, &name).is_some(), "{game}: {name}");
            }
        }
        for name in ["Animation Speed", "Health", "Souls", "Runes"] {
            assert!(!without.iter().any(|other| is_name(other, name)), "{name}");
        }
    }

    #[test]
    fn values_have_no_tail_of_digits() {
        assert_eq!(Range::text(0.1 + 0.2), "0.3");
        assert_eq!(Range::text(1.), "1");
        assert_eq!(Range::up_to(0.).most, 1.);
    }
}
