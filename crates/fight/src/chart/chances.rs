//! What earlier answers leave of a roll: after a "no" to `roll <= 30`, a
//! "yes" to `roll <= 60` comes in 30 of the other 70, not in 60 of 100.
use super::{Condition, Exit, Page};
use std::collections::BTreeMap;

/// The part of each roll that is still possible, in percent of all of it.
type Left = BTreeMap<String, (f64, f64)>;

/// What is known on either of two ways to a block.
fn either(a: &Left, b: &Left) -> Left {
    let both = a.iter().filter_map(|(roll, (low, high))| {
        let (other_low, other_high) = b.get(roll)?;
        Some((roll.clone(), (low.min(*other_low), high.max(*other_high))))
    });
    both.collect()
}

/// Puts the chance of a yes in a condition's rolls; what its yes and its no
/// leave of them.
fn settle(condition: &mut Condition, left: &Left) -> (Left, Left) {
    match condition {
        Condition::Not(inner) => {
            let (yes, no) = settle(inner, left);
            (no, yes)
        }
        Condition::All(parts) => {
            // Which of several said no isn't known.
            let only = parts.len() == 1;
            let (mut yes, mut no) = (left.clone(), left.clone());
            for part in parts {
                let answers = settle(part, &yes);
                yes = answers.0;
                if only {
                    no = answers.1;
                }
            }
            (yes, no)
        }
        Condition::Any(parts) => {
            let only = parts.len() == 1;
            let (mut yes, mut no) = (left.clone(), left.clone());
            for part in parts {
                let answers = settle(part, &no);
                no = answers.1;
                if only {
                    yes = answers.0;
                }
            }
            (yes, no)
        }
        Condition::Random {
            roll, op, percent, ..
        } if !roll.contains('(') => {
            let (low, high) = left.get(roll).copied().unwrap_or((0., 100.));
            let (taken, other) = match op.as_str() {
                "<" | "<=" => ((0., *percent), (*percent, 100.)),
                ">" | ">=" => ((100. - *percent, 100.), (0., 100. - *percent)),
                _ => return (left.clone(), left.clone()),
            };
            let within = |(from, to): (f64, f64)| {
                let from = from.clamp(low, high);
                (from, to.clamp(from, high))
            };
            let (yes, no) = (within(taken), within(other));
            if high > low {
                let chance = (yes.1 - yes.0) / (high - low) * 100.;
                *percent = (chance * 1e8).round() / 1e8;
            }
            let with = |part| {
                let mut left = left.clone();
                left.insert(roll.clone(), part);
                left
            };
            (with(yes), with(no))
        }
        _ => (left.clone(), left.clone()),
    }
}

pub(super) fn settle_page(page: &mut Page) {
    let mut before = BTreeMap::<usize, Left>::new();
    let targets = |exit: &Exit| match exit {
        Exit::Return => vec![],
        Exit::Goto(to) => vec![*to],
        Exit::Branch { yes, no, .. } => vec![*yes, *no],
    };
    // Nothing is known where a loop starts over.
    let loops = page.blocks.iter().flat_map(|(id, block)| {
        let back = targets(&block.exit).into_iter().filter(|to| to <= id);
        back.map(|to| (to, Left::new())).collect::<Vec<_>>()
    });
    before.extend(loops);
    for (id, block) in &mut page.blocks {
        let mut left = before.remove(id).unwrap_or_default();
        for step in &block.steps {
            if let Some((set, _)) = step.text.split_once(" = ") {
                left.retain(|roll, _| !set.split(", ").any(|set| set == roll));
            }
        }
        let mut reach = |to: usize, left: Left| {
            if to > *id {
                let known = before.get(&to).map(|known| either(known, &left));
                before.insert(to, known.unwrap_or(left));
            }
        };
        match &mut block.exit {
            Exit::Return => {}
            Exit::Goto(to) => reach(*to, left),
            Exit::Branch {
                condition, yes, no, ..
            } => {
                let answers = settle(condition, &left);
                reach(*yes, answers.0);
                reach(*no, answers.1);
            }
        }
    }
}
