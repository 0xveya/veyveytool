use super::{Phase, Place, Plan, Range, Side};
use crate::tree::{ActNode, Combo, ComboRange, ComboSide, State};
use crate::{Outcome, Step, Tree};

fn side(from: f32, to: f32, ranges: &[(f32, &[u32])]) -> Side {
    let ends = ranges.iter().skip(1).map(|(from, _)| Some(*from));
    Side {
        spans: vec![(from, to)],
        ranges: (ranges.iter().zip(ends.chain([None])))
            .map(|((from, acts), to)| Range {
                from: *from,
                to,
                acts: acts
                    .iter()
                    .map(|act| (*act, 1. / acts.len() as f64))
                    .collect(),
                none: 0.,
                idle: None,
            })
            .collect(),
    }
}

fn phase(sides: Vec<Side>) -> Phase {
    Phase {
        hp_from: 0.,
        hp_to: 1.,
        first: vec![],
        sides,
    }
}

/// The plan as indented lines.
fn lines(plan: &Plan) -> Vec<String> {
    fn write(plan: &Plan, depth: usize, out: &mut Vec<String>) {
        match plan {
            Plan::Pick(range) => {
                let acts: Vec<String> = range.acts.iter().map(|(act, _)| act.to_string()).collect();
                if let Some(line) = out.last_mut() {
                    line.push_str(&format!(": {}", acts.join(" ")));
                } else {
                    out.push(acts.join(" "));
                }
            }
            Plan::Ask(answers) => {
                for (place, plan) in answers {
                    out.push(format!("{}{}", "  ".repeat(depth), place.label()));
                    write(plan, depth + 1, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    write(plan, 0, &mut out);
    out
}

#[test]
fn sides_that_only_differ_up_close_share_the_far_rows() {
    // Morgott: in front and to the sides the same beyond 5 m, and his own
    // moves behind him.
    let far: [(f32, &[u32]); 2] = [(5., &[20]), (8., &[10])];
    let sides = vec![
        side(285., 75., &[(0., &[6, 1]), far[0], far[1]]),
        side(75., 135., &[(0., &[2, 4]), far[0], far[1]]),
        side(135., 225., &[(0., &[8]), (7., &[47])]),
        side(225., 285., &[(0., &[5]), far[0], far[1]]),
    ];
    assert_eq!(
        lines(&phase(sides).plan()),
        [
            "Under 5 m",
            "  Front: 6 1",
            "  Right: 2 4",
            "  Behind: 8",
            "  Left: 5",
            "5 to 7 m",
            "  Not behind: 20",
            "  Behind: 8",
            "7 to 8 m",
            "  Not behind: 20",
            "  Behind: 47",
            "Over 8 m",
            "  Not behind: 10",
            "  Behind: 47",
        ]
    );
}

#[test]
fn a_side_that_only_matters_up_close_is_asked_about_there() {
    let sides = vec![
        side(270., 90., &[(0., &[1]), (4., &[3])]),
        side(90., 270., &[(0., &[2]), (4., &[3])]),
    ];
    assert_eq!(
        lines(&phase(sides).plan()),
        ["Under 4 m", "  Front: 1", "  Behind: 2", "Over 4 m: 3"]
    );
}

#[test]
fn nothing_is_asked_when_nothing_differs() {
    assert_eq!(
        lines(&phase(vec![side(0., 360., &[(0., &[7])])]).plan()),
        ["7"]
    );
    assert_eq!(phase(vec![]).plan(), Plan::Ask(vec![]));
}

#[test]
fn every_place_keeps_its_picks() {
    let sides = vec![
        side(330., 30., &[(0., &[1]), (3., &[2]), (9., &[3])]),
        side(30., 150., &[(0., &[1]), (6., &[2])]),
        side(150., 210., &[(0., &[4]), (3., &[2]), (6., &[5])]),
        side(210., 330., &[(0., &[1]), (3., &[5]), (9., &[3])]),
    ];
    let phase = phase(sides);
    let plan = phase.plan();
    // Side, distance, side would be shorter here, but harder to follow.
    fn questions(plan: &Plan) -> usize {
        match plan {
            Plan::Pick(_) => 0,
            Plan::Ask(answers) => {
                let next = answers.iter().map(|(_, plan)| questions(plan));
                1 + next.max().unwrap_or(0)
            }
        }
    }
    assert_eq!(questions(&plan), 2);
    fn at(plan: &Plan, angle: f32, distance: f32) -> Vec<Vec<u32>> {
        match plan {
            Plan::Pick(range) => vec![range.acts.iter().map(|(act, _)| *act).collect()],
            Plan::Ask(answers) => (answers.iter())
                .filter(|(place, _)| match place {
                    Place::Side(side) => side.contains(angle),
                    Place::Distance { from, to } => {
                        distance >= *from && to.is_none_or(|to| distance < to)
                    }
                })
                .flat_map(|(_, plan)| at(plan, angle, distance))
                .collect(),
        }
    }
    for angle in (0..360).step_by(15).map(|angle| angle as f32) {
        for distance in [0., 2.9, 3.1, 5.9, 6.1, 8.9, 9.1, 30.] {
            let side = phase.sides.iter().find(|side| side.contains(angle));
            let range = side.unwrap().ranges.iter().find(|r| r.contains(distance));
            let acts: Vec<u32> = range.unwrap().acts.iter().map(|(act, _)| *act).collect();
            assert_eq!(at(&plan, angle, distance), [acts], "{angle}° {distance} m");
        }
    }
}

#[test]
fn attacks_that_go_on_alike_are_told_once() {
    let attack = |anim| Step::Attack {
        anim,
        goal: "Attack".into(),
    };
    let outcome = |steps| Outcome { chance: 1., steps };
    let act = |anim| ActNode {
        plan: vec![outcome(vec![attack(anim)])],
        elsewhere: vec![],
        cooldown: vec![],
        sets: Default::default(),
        next: vec![],
        observes: vec![],
    };
    let range = |from, to, steps| ComboRange {
        from,
        to,
        outcomes: vec![outcome(steps)],
    };
    let combo = |effect, next| Combo {
        places: vec![(0, 0)],
        effect,
        sides: vec![ComboSide {
            spans: vec![(0., 360.)],
            ranges: vec![
                range(0., Some(5.), vec![Step::Observe(2), attack(next)]),
                range(5., None, vec![Step::Replan]),
            ],
        }],
    };
    let tree = Tree {
        states: vec![State {
            when: vec![],
            phases: vec![phase(vec![])],
        }],
        combos: vec![combo(1, 3002), combo(2, 3003)],
        acts: [(1, act(3000)), (2, act(3001))].into(),
        // 3009 is never used.
        signals: [
            (3000, vec![1]),
            (3001, vec![1]),
            (3002, vec![2]),
            (3009, vec![2]),
        ]
        .into(),
        ..Tree::default()
    };
    let follows = tree.follows(1.);
    let told: Vec<_> = (follows.iter())
        .map(|follow| {
            (
                follow.after.clone(),
                lines(&follow.plan),
                follow.chains.clone(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (
                vec![3000, 3001],
                vec!["Under 5 m: 0".to_owned()],
                vec![vec![attack(3002)]]
            ),
            (
                vec![3002],
                vec!["Under 5 m: 0".to_owned()],
                vec![vec![attack(3003)]]
            ),
        ]
    );
}
