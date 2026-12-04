//! `fight <script.lua | luabnd> [file filter]`: act odds, bands and plans.
use veyveytool_fight::*;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = std::fs::read(&args[0]).unwrap();
    let chunks: Vec<Vec<u8>> = if data.starts_with(b"\x1bLua") {
        vec![data]
    } else {
        let raw = if data.starts_with(b"DCX") {
            veyveytool_formats_dcx(&data)
        } else {
            data
        };
        let _ = raw;
        unimplemented!("pass a .lua file")
    };
    for chunk in chunks {
        let functions = veyveytool_luadec::decompile_chunk(&chunk).unwrap();
        let fight = Fight::new(&functions);
        println!("activate: {:?}", fight.activate().map(|f| &f.name));
        for d in [1.0f32, 3.0, 5.0, 9.0] {
            let odds = fight.odds(&Situation {
                distance: d,
                ..Default::default()
            });
            let list: Vec<String> = odds
                .acts
                .iter()
                .map(|a| format!("act{} {:.0}%", a.act, a.chance * 100.0))
                .collect();
            println!(
                "at {d} m: {}  (none {:.0}%, {} assumptions{})",
                list.join(", "),
                odds.none * 100.0,
                odds.assumptions.len(),
                if odds.incomplete { ", incomplete" } else { "" }
            );
        }
        for b in fight.bands(&Situation::default(), 12.0, 0.5) {
            println!("  {:.1}-{:.1} m: {:?}", b.from, b.to, b.acts);
        }
        for act in [1, 2, 3, 4, 5] {
            for o in fight.plan(act, &Situation::default()) {
                println!(
                    "  act{act} {:.0}%: {}",
                    o.chance * 100.0,
                    o.steps
                        .iter()
                        .map(Step::describe)
                        .collect::<Vec<_>>()
                        .join(" → ")
                );
            }
        }
        for o in fight.after_plan(&Situation::default()) {
            println!(
                "  after {:.0}%: {}",
                o.chance * 100.0,
                o.steps
                    .iter()
                    .map(Step::describe)
                    .collect::<Vec<_>>()
                    .join(" → ")
            );
        }
        println!("memory read: {:?}", fight.memory_reads());
        for d in [3.0f32, 9.0] {
            let sit = Situation {
                distance: d,
                numbers: [(0, 1.0)].into(),
                ..Default::default()
            };
            let odds = fight.odds(&sit);
            println!(
                "memory #0=1 at {d} m: {}  assumptions {:?}",
                odds.acts
                    .iter()
                    .map(|a| format!("act{} {:.0}%", a.act, a.chance * 100.0))
                    .collect::<Vec<_>>()
                    .join(", "),
                odds.assumptions
            );
        }
        if let Some(first) = fight.odds(&Situation::default()).acts.first() {
            let (set, next) = fight.follow_up(first.act, &Situation::default());
            println!(
                "after act{} (sets {set:?}): {}",
                first.act,
                next.acts
                    .iter()
                    .map(|a| format!("act{} {:.0}%", a.act, a.chance * 100.0))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        if let Some(a) = fight.activate() {
            let h = fight.flowchart(a);
            println!("{}", h.source());
        }
    }
}
fn veyveytool_formats_dcx(d: &[u8]) -> Vec<u8> {
    d.to_vec()
}
