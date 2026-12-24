//! `tree <luabnd> [file filter]`: the fight tree of every battle script.
use std::time::Instant;
use veyveytool_fight::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = std::fs::read(&args[0]).unwrap();
    let filter = args.get(1).cloned().unwrap_or_default();
    for file in veyveytool_formats::bnd::read(&data).unwrap() {
        if !file.name.ends_with(".lua") || !file.name.contains(&filter) {
            continue;
        }
        let Ok(functions) = veyveytool_luadec::decompile_chunk(&file.data) else {
            continue;
        };
        let fight = Fight::new(&functions);
        if !fight.has_activate() {
            continue;
        }
        let t = Instant::now();
        let tree = fight.tree(&Situation::default());
        println!(
            "== {} ({:.2}s)",
            file.file_name(),
            t.elapsed().as_secs_f64()
        );
        for state in &tree.states {
            if tree.states.len() > 1 {
                println!("{}", state.label());
            }
            for phase in &state.phases {
                println!("{}", phase.label());
                for first in &phase.first {
                    println!("  {}: {}", first.label(), first.describe());
                }
                for side in &phase.sides {
                    println!("  {} ({})", side.label(), side.degrees());
                    for r in &side.ranges {
                        let acts: Vec<String> = r
                            .acts
                            .iter()
                            .map(|(a, c)| format!("Act{a:02} {:.0}%", c * 100.0))
                            .collect();
                        println!("    {:<20} {}", r.label(), acts.join(" · "));
                    }
                }
            }
        }
        for (act, node) in &tree.acts {
            let top = node.plan.first().map(|o| {
                o.steps
                    .iter()
                    .map(Step::describe)
                    .collect::<Vec<_>>()
                    .join(" → ")
            });
            println!(
                "  Act{act:02}: {}  cd {:?} next {:?}",
                top.unwrap_or_default(),
                node.cooldown,
                node.next.iter().take(3).collect::<Vec<_>>()
            );
        }
    }
}
