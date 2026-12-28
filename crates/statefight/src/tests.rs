use super::*;
use veyveytool_esd::{Command, Condition};

const PART: i32 = 2_000_000_000;

const AT_LEAST: u8 = 0x94;
const AT_MOST: u8 = 0x93;
const LESS: u8 = 0x91;
const EQUAL: u8 = 0x95;
const NOT_EQUAL: u8 = 0x96;

fn number(value: i32) -> Vec<u8> {
    [&[0x82][..], &value.to_le_bytes()].concat()
}

fn ask(id: i32, args: &[i32]) -> Vec<u8> {
    let args = std::iter::once(&id).chain(args).map(|arg| number(*arg));
    let mut code: Vec<u8> = args.flatten().collect();
    code.push(0x84 + u8::try_from(code.len() / 5 - 1).unwrap());
    code
}

fn compare(question: Vec<u8>, how: u8, value: i32) -> Vec<u8> {
    [question, number(value), vec![how]].concat()
}

fn command(bank: i32, id: i32, args: &[i32]) -> Command {
    let args = args.iter().map(|arg| number(*arg)).collect();
    Command { bank, id, args }
}

fn way(when: Vec<u8>, target: i64) -> Condition {
    Condition {
        target: Some(target),
        pass: Vec::new(),
        subconditions: Vec::new(),
        evaluator: when,
    }
}

/// Ends the group once it is free to attack again.
fn over() -> Condition {
    Condition {
        target: None,
        pass: vec![command(7, -1, &[0])],
        ..way(ask(5000, &[]), 0)
    }
}

fn state(entry: Vec<Command>, conditions: Vec<Condition>) -> veyveytool_esd::State {
    veyveytool_esd::State {
        id: 0,
        conditions,
        entry,
        exit: Vec::new(),
        during: Vec::new(),
    }
}

fn attack(id: i32) -> veyveytool_esd::State {
    state(vec![command(1, 5204, &[id, 0])], vec![over()])
}

type States = Vec<veyveytool_esd::State>;

/// One mode that does what `part` says over and over.
fn machine(part: States) -> Esd {
    let returned = [vec![0xB9, 0xBA], vec![NOT_EQUAL]].concat();
    let mode = vec![
        state(vec![command(6, PART, &[])], vec![way(returned, 1)]),
        state(Vec::new(), vec![way(number(1), 0)]),
    ];
    let numbered = |states: States| (0..).zip(states).collect();
    Esd {
        name: None,
        groups: BTreeMap::from([(10, numbered(mode)), (PART.into(), numbered(part))]),
    }
}

fn moves() -> Moves {
    let ids = [65_101_010, 65_101_020, 65_111_010, 65_121_010, 65_131_010];
    Moves::new(ids.map(|id| (id, id)))
}

fn odds(range: &Range) -> Vec<(u32, f64)> {
    let acts = range.acts.iter();
    acts.map(|(act, chance)| (*act, (chance * 100.).round()))
        .collect()
}

#[test]
fn odds_by_hp_distance_and_roll() {
    let picks = vec![
        way(compare(ask(5200, &[]), LESS, 50), 4),
        way(compare(ask(7001, &[]), AT_LEAST, 5), 3),
        way(compare(ask(1, &[0]), AT_MOST, 25), 1),
        way(number(1), 2),
    ];
    let part = vec![
        state(vec![command(1, 1, &[0, 1, 100])], picks),
        attack(10),
        attack(11),
        attack(12),
        attack(13),
    ];
    let esd = machine(part);
    assert!(picks_attacks(&esd));
    let tree = tree(&esd, &moves()).expect("a fight");
    let [state] = tree.states.as_slice() else {
        panic!("one mode: {:?}", tree.states);
    };
    let [high, low] = state.phases.as_slice() else {
        panic!("two phases: {:?}", state.phases);
    };
    assert_eq!((high.hp_from, high.hp_to), (0.5, 1.));
    assert!(high.sides[0].is_all_around());
    let [near, far] = high.sides[0].ranges.as_slice() else {
        panic!("near and far: {:?}", high.sides);
    };
    assert_eq!((near.from, near.to, far.to), (0., Some(5.), None));
    assert_eq!(odds(near), [(11, 75.), (10, 25.)]);
    assert_eq!(odds(far), [(12, 100.)]);
    assert_eq!(odds(&low.sides[0].ranges[0]), [(13, 100.)]);
    assert_eq!(attacks_of(&tree.acts[&10]), [65_101_010, 65_101_020]);
}

#[test]
fn every_number_of_a_roll_belongs_to_an_attack() {
    let between = |from, to| {
        let from = compare(ask(1, &[0]), AT_LEAST, from);
        let to = compare(ask(1, &[0]), AT_MOST, to);
        [from, to, vec![0x98]].concat()
    };
    let one = compare(ask(1, &[0]), EQUAL, 10);
    let picks = vec![
        way(between(1, 7), 1),
        way(between(8, 9), 2),
        way(one, 3),
        way(number(1), 4),
    ];
    let part = vec![
        state(vec![command(1, 1, &[0, 1, 10])], picks),
        attack(10),
        attack(11),
        attack(12),
        attack(13),
    ];
    let tree = tree(&machine(part), &moves()).expect("a fight");
    let picks = odds(&tree.states[0].phases[0].sides[0].ranges[0]);
    assert_eq!(picks, [(10, 70.), (11, 20.), (12, 10.)]);
}

#[test]
fn a_combo_may_stop_early() {
    // Attack 10 goes on to its second hit two times out of five.
    let hits = state(
        vec![command(1, 5204, &[10, 0]), command(1, 1, &[0, 1, 100])],
        vec![
            way(compare(ask(1, &[0]), AT_MOST, 60), 1),
            way(number(1), 2),
        ],
    );
    let stops = state(vec![command(1, 5208, &[])], vec![over()]);
    let goes_on = state(Vec::new(), vec![over()]);
    let tree = tree(&machine(vec![hits, stops, goes_on]), &moves()).expect("a fight");
    let plan = &tree.acts[&10].plan;
    let told: Vec<_> = (plan.iter())
        .map(|outcome| (outcome.steps.len(), (outcome.chance * 100.).round()))
        .collect();
    assert_eq!(told, [(1, 60.), (2, 40.)]);
}

#[test]
fn a_side_only_has_its_own_attack_there() {
    // Anywhere from its front clockwise to its back is its right.
    let picks = vec![way(ask(7003, &[0, 179]), 1), way(number(1), 2)];
    let part = vec![state(Vec::new(), picks), attack(10), attack(11)];
    let tree = tree(&machine(part), &moves()).expect("a fight");
    let phase = &tree.states[0].phases[0];
    let at = |angle: f32| {
        let side = phase.sides.iter().find(|side| side.contains(angle));
        odds(&side.expect("a side").ranges[0])
    };
    assert_eq!(at(90.), [(10, 100.)]);
    assert_eq!(at(270.), [(11, 100.)]);
}

#[test]
fn an_attack_from_further_away_begins_with_a_walk() {
    // Up to 5 m away it hits. From further away it walks up to you first, and
    // hits in another way. If that takes too long it gives up on it.
    let part = vec![
        state(
            vec![],
            vec![way(compare(ask(7001, &[]), LESS, 5), 1), way(number(1), 2)],
        ),
        attack(10),
        state(
            vec![command(1, 5505, &[])],
            vec![
                way(compare(ask(7001, &[]), LESS, 3), 3),
                way(compare(ask(3, &[]), AT_LEAST, 3), 4),
            ],
        ),
        attack(11),
        attack(12),
    ];
    let tree = tree(&machine(part), &moves()).expect("a fight");
    let ranges = &tree.states[0].phases[0].sides[0].ranges;
    let [near, far] = ranges.as_slice() else {
        panic!("near and far: {ranges:?}");
    };
    assert_eq!((near.to, odds(near)), (Some(5.), vec![(10, 100.)]));
    assert_eq!((far.to, odds(far)), (None, vec![(11, 100.)]));
    assert_eq!(far.none, 0.);
}

/// Where a range ends, and its odds.
type Ends = (Option<f32>, Vec<(u32, f64)>);

/// The ranges in the direction of `angle`.
fn towards(tree: &Tree, angle: f32) -> Vec<Ends> {
    let mut sides = tree.states[0].phases[0].sides.iter();
    let side = sides.find(|side| side.contains(angle)).expect("a side");
    let ranges = side.ranges.iter();
    ranges.map(|range| (range.to, odds(range))).collect()
}

#[test]
fn a_step_at_a_time_gets_it_to_you_too() {
    // Further than 5 m away it takes a step, however far that is, and looks
    // again.
    let near = compare(ask(7001, &[]), AT_MOST, 5);
    let part = vec![
        state(Vec::new(), vec![way(near, 1), way(number(1), 2)]),
        attack(10),
        state(vec![command(1, 5505, &[])], vec![over()]),
    ];
    let tree = tree(&machine(part), &moves()).expect("a fight");
    assert_eq!(towards(&tree, 0.), [(None, vec![(10, 100.)])]);
}

#[test]
fn an_attack_to_the_front_begins_with_a_turn() {
    let turning = state(
        Vec::new(),
        vec![
            way(compare(ask(7002, &[]), AT_MOST, 30), 1),
            way(compare(ask(5622, &[]), EQUAL, 0), 2),
        ],
    );
    let turning = veyveytool_esd::State {
        during: vec![command(5, 5903, &[1])],
        ..turning
    };
    let tree = tree(&machine(vec![turning, attack(10), attack(11)]), &moves()).expect("a fight");
    assert_eq!(towards(&tree, 0.), [(None, vec![(10, 100.)])]);
    assert_eq!(towards(&tree, 180.), [(None, vec![(10, 100.)])]);
}

#[test]
fn an_attack_can_belong_to_a_spot_beside_it() {
    // A foot 4 m to its right, 3 m around it.
    let picks = vec![
        way(compare(ask(7016, &[4, 0, 0]), AT_MOST, 3), 1),
        way(number(1), 2),
    ];
    let part = vec![state(Vec::new(), picks), attack(10), attack(11)];
    let tree = tree(&machine(part), &moves()).expect("a fight");
    let one = |to, act| (to, vec![(act, 100.)]);
    assert_eq!(
        towards(&tree, 90.),
        [one(Some(1.), 11), one(Some(7.), 10), one(None, 11)]
    );
    assert_eq!(towards(&tree, 270.), [(None, vec![(11, 100.)])]);
}

#[test]
fn a_weapon_it_changes_to_is_the_one_it_has() {
    let has = compare(ask(5100, &[]), EQUAL, 1);
    let part = vec![
        state(vec![command(1, 5210, &[1])], vec![way(has, 1)]),
        attack(10),
    ];
    let tree = tree(&machine(part), &moves()).expect("a fight");
    assert_eq!(towards(&tree, 0.), [(None, vec![(10, 100.)])]);
}

#[test]
fn one_that_lies_down_with_one_hp_still_fights() {
    let lies = compare(ask(5209, &[]), AT_MOST, 1);
    let part = vec![
        state(Vec::new(), vec![way(lies, 2), way(number(1), 1)]),
        attack(10),
        state(Vec::new(), Vec::new()),
    ];
    let tree = tree(&machine(part), &moves()).expect("a fight");
    assert_eq!(towards(&tree, 0.), [(None, vec![(10, 100.)])]);
}

#[test]
fn nothing_to_pick_is_no_fight() {
    let esd = machine(vec![state(Vec::new(), vec![over()])]);
    assert!(!picks_attacks(&esd));
    assert!(tree(&esd, &moves()).is_none());
}

#[test]
fn chart_keeps_guarded_commands_and_the_next_transition() {
    use veyveytool_fight::chart::{Action, Condition as Test, Exit};
    let mut guarded = command(5, 5204, &[0, 10, 0]);
    guarded.args[0] = ask(7018, &[1, 5]);
    let part = machine(vec![
        state(
            vec![command(1, 1, &[0, 1, 100]), guarded],
            vec![
                way(compare(ask(1, &[0]), AT_MOST, 30), 1),
                way(compare(ask(5200, &[]), LESS, 50), 2),
            ],
        ),
        attack(11),
        attack(12),
    ]);
    let chart = chart(&part, &moves());
    let p = &chart.pages[1];
    let Exit::Branch {
        condition: Test::All(bounds),
        yes,
        no,
        ..
    } = &p.blocks[&0].exit
    else {
        panic!()
    };
    assert_eq!(bounds.len(), 2);
    assert!(matches!(p.blocks[yes].steps[0].action, Action::Act(10)));
    assert_eq!(chart.acts[&10].animations, [65_101_010, 65_101_020]);
    let Exit::Goto(during) = p.blocks[no].exit else {
        panic!()
    };
    let Exit::Goto(first) = p.blocks[&during].exit else {
        panic!()
    };
    let Exit::Branch {
        condition: Test::Random { percent: 30., .. },
        no,
        ..
    } = &p.blocks[&first].exit
    else {
        panic!()
    };
    assert_eq!(chart.phases, [p.blocks[no].id]);
    let Exit::Branch {
        condition: Test::HpShare { value, .. },
        no,
        ..
    } = &p.blocks[no].exit
    else {
        panic!()
    };
    assert_eq!(value, "0.5");
    assert!(matches!(p.blocks[no].exit,Exit::Goto(n) if n==during));
}

#[test]
fn chart_follows_an_attack_argument_across_groups() {
    let mut esd = machine(vec![attack(0)]);
    let id = vec![0x40, 0xb8];
    let wrapper = PART + 1;
    let mut call = command(6, PART, &[]);
    call.args.push(id.clone());
    esd.groups
        .insert(wrapper.into(), [(0, state(vec![call], vec![]))].into());
    esd.groups
        .get_mut(&i64::from(PART))
        .unwrap()
        .get_mut(&0)
        .unwrap()
        .entry[0]
        .args[0] = id;
    esd.groups.get_mut(&10).unwrap().get_mut(&0).unwrap().entry[0] = command(6, wrapper, &[10]);
    let chart = chart(&esd, &moves());
    assert_eq!(chart.acts[&10].animations, [65_101_010, 65_101_020]);
}

#[test]
fn chart_knows_what_an_earlier_question_kept() {
    use veyveytool_fight::chart::{Condition as Test, Exit};
    const KEEP: u8 = 0xA7;
    const KEPT: u8 = 0xAF;
    const EQUAL: u8 = 0x95;
    let first = compare([ask(5900, &[3]), vec![KEEP]].concat(), EQUAL, 37);
    let second = compare(compare(vec![KEPT], EQUAL, 38), NOT_EQUAL, 0);
    let part = machine(vec![
        state(vec![], vec![way(first, 1), way(second, 2)]),
        attack(11),
        attack(12),
    ]);
    let chart = chart(&part, &moves());
    let blocks = chart.pages[1].blocks.values();
    let mut counters = blocks.filter_map(|block| match &block.exit {
        Exit::Branch {
            condition: Test::Counter { key, value, .. },
            ..
        } => Some((key.as_str(), value.as_str())),
        _ => None,
    });
    assert_eq!(counters.next(), Some(("f5900(3)", "37")));
    assert_eq!(counters.next(), Some(("f5900(3)", "38")));
}

#[test]
fn chart_reads_a_roll_of_another_state() {
    use veyveytool_fight::chart::{Condition as Test, Exit};
    let roll = compare(compare(ask(1, &[2]), AT_LEAST, 200), NOT_EQUAL, 0);
    let far = compare(ask(7001, &[]), AT_LEAST, 5);
    let both = [roll, far, vec![0x98]].concat();
    let part = machine(vec![state(vec![], vec![way(both, 1)]), attack(11)]);
    let chart = chart(&part, &moves());
    let mut blocks = chart.pages[1].blocks.values();
    let parts = blocks.find_map(|block| match &block.exit {
        Exit::Branch {
            condition: Test::All(parts),
            ..
        } => Some(parts),
        _ => None,
    });
    let [Test::Other(roll), Test::Distance { value, .. }] = parts.unwrap().as_slice() else {
        panic!()
    };
    assert_eq!(roll, "f1(2) >= 200 != 0");
    assert_eq!(value, "5");
}
