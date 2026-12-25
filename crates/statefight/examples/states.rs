//! `states <ai.esd> <ids>`: the fight in a script, with the animation ids of
//! the enemy in a file, one a line.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let script = std::fs::read(&args[0]).expect("script");
    let esd = veyveytool_esd::parse(&script).expect("a state machine");
    let ids = args
        .get(1)
        .map(|path| std::fs::read_to_string(path).expect("ids"));
    let ids = ids.unwrap_or_default();
    let ids = ids.lines().filter_map(|id| id.trim().parse().ok());
    let moves = veyveytool_statefight::Moves::new(ids.map(|id: u64| (id, id)));
    if let Some(distance) = args.get(2) {
        let distance = distance.parse().expect("a distance");
        for mode in esd.groups.keys().filter(|id| **id < 1_000_000) {
            println!("mode {mode}");
            let mut ends = veyveytool_statefight::ends(&esd, &moves, *mode, distance);
            ends.sort_by(|a, b| b.0.total_cmp(&a.0));
            println!("  {} ways", ends.len());
            for (chance, first, places) in ends.iter().take(12) {
                println!("  {chance:.3} {first:?} {places:?}");
            }
        }
        return;
    }
    let start = std::time::Instant::now();
    let Some(tree) = veyveytool_statefight::tree(&esd, &moves) else {
        println!("nothing attacks");
        return;
    };
    println!("{:?}, incomplete: {}", start.elapsed(), tree.incomplete);
    for state in &tree.states {
        println!("== {}", state.label());
        for phase in &state.phases {
            let first: Vec<String> = phase.first.iter().map(|first| first.describe()).collect();
            println!("  {} {}", phase.label(), first.join(", "));
            for side in &phase.sides {
                println!("    {} {}", side.label(), side.degrees());
                for range in &side.ranges {
                    let acts = range.acts.iter();
                    let acts: Vec<String> = acts
                        .map(|(act, chance)| format!("{act}: {:.0}%", chance * 100.))
                        .collect();
                    println!(
                        "      {}: {} (none {:.0}%)",
                        range.label(),
                        acts.join(", "),
                        range.none * 100.
                    );
                }
            }
        }
    }
    for outcome in &tree.after {
        let steps: Vec<String> = outcome.steps.iter().map(|step| step.describe()).collect();
        println!("after {:.0}% {}", outcome.chance * 100., steps.join(" → "));
    }
    for (act, node) in &tree.acts {
        println!("act {act}");
        for outcome in &node.plan {
            let steps: Vec<String> = outcome.steps.iter().map(|step| step.describe()).collect();
            println!("   {:.0}% {}", outcome.chance * 100., steps.join(" → "));
        }
    }
}
