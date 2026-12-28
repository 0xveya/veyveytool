//! Emit one chart per battle script, for comparison with independent sources.
//! Pass raw Lua chunks or binders. STARTED is an optional animation → effects JSON file.
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use veyveytool_fight::chart::{Condition, Exit};
use veyveytool_fight::{Fight, Situation, chart::Chart};
use veyveytool_luadec::{Exit as LuaExit, FunctionView, decompile_chunk};

// Expand grouped short-circuit conditions against the original graph. Check
// both targets even on branches never taken by the random situations.
fn verify(functions: &[FunctionView], chart: &Chart) {
    assert_eq!(functions.len(), chart.pages.len());
    for (f, p) in functions.iter().zip(&chart.pages) {
        assert_eq!(f.name, p.function);
        let source: BTreeMap<_, _> = f.graph.blocks.iter().map(|b| (b.id, b)).collect();
        let mut count = 0;
        for (&id, b) in &p.blocks {
            let mut original = source[&id];
            count += 1;
            let mut steps = b.steps.iter();
            for s in &original.stmts {
                assert!(
                    steps.any(|step| step.text == s.text),
                    "{} block {id}: {}",
                    f.name,
                    s.text
                );
            }
            match &b.exit {
                Exit::Branch {
                    condition,
                    tests,
                    yes,
                    no,
                } => {
                    let mut part = condition;
                    for (i, (pc, test)) in tests.iter().enumerate() {
                        let LuaExit::Branch {
                            cond,
                            yes: a,
                            no: b,
                        } = &original.exit
                        else {
                            panic!("{} block {id}", f.name)
                        };
                        assert_eq!(*pc, original.start);
                        assert_eq!(test, cond);
                        if i + 1 == tests.len() {
                            assert_eq!((yes, no), (a, b));
                        } else {
                            part = match part {
                                Condition::All(cs) => {
                                    assert_eq!(b, no);
                                    &cs[1]
                                }
                                Condition::Any(cs) => {
                                    assert_eq!(b, yes);
                                    &cs[1]
                                }
                                _ => panic!("{} block {id}", f.name),
                            };
                            original = source[a];
                            assert!(original.stmts.is_empty());
                            count += 1;
                        }
                    }
                }
                Exit::Return => assert!(matches!(original.exit, LuaExit::Return)),
                Exit::Goto(next) => assert!(matches!(original.exit,LuaExit::Goto(n) if n==*next)),
            }
        }
        assert_eq!(count, source.len());
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let started: BTreeMap<u64, Vec<i64>> = std::env::var_os("STARTED")
        .map(std::fs::read)
        .transpose()?
        .map(|data| serde_json::from_slice(&data))
        .transpose()?
        .unwrap_or_default();
    let mut out = BufWriter::new(std::io::stdout().lock());
    let mut emit = |name: &str, data: &[u8]| -> Result<(), Box<dyn std::error::Error>> {
        let functions = decompile_chunk(data).map_err(|e| format!("{name}: {e}"))?;
        let mut chart = Chart::from_lua(&functions);
        verify(&functions, &chart);
        chart.tie_signals(&started);
        for signal in &chart.signals {
            for &animation in &signal.animations {
                assert!(
                    chart
                        .signals_for(animation, &started)
                        .iter()
                        .any(|s| std::ptr::eq(*s, signal))
                );
            }
        }
        let samples = std::env::var("SAMPLES")
            .ok()
            .map(|n| n.parse::<u32>())
            .transpose()?
            .unwrap_or(0);
        let mut results = Vec::new();
        if samples > 0 {
            let fight = Fight::new(&functions);
            if fight.has_activate() {
                let mut seed = 7943u32;
                let mut next = || {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    seed
                };
                for i in 0..samples {
                    let mut sit = Situation {
                        distance: (next() % 25000) as f32 / 1000. - 1.,
                        hp: (next() % 1000) as f32 / 1000.,
                        angle: (next() % 360) as f32,
                        ..Default::default()
                    };
                    if i % 2 == 1 {
                        sit.numbers = (0..10).map(|k| (k, ((next() >> 16) % 8) as f64)).collect();
                        if name.starts_with("LastBoss_") {
                            sit.numbers
                                .insert(2, [49., 50., 75., 100., 150.][(i as usize / 2) % 5]);
                        }
                    }
                    let odds = fight.odds(&sit);
                    results.push((
                        f64::from(sit.distance),
                        f64::from(sit.hp),
                        f64::from(sit.angle),
                        sit.numbers,
                        odds,
                    ));
                }
            }
        }
        serde_json::to_writer(&mut out, &(name, chart, results))?;
        writeln!(out)?;
        Ok(())
    };
    for input in std::env::args().skip(1) {
        let data = std::fs::read(&input)?;
        if data.starts_with(b"\x1bLua") {
            emit(&input, &data)?;
            continue;
        }
        for file in veyveytool_formats::bnd::read(&data)? {
            let suffix = if std::env::var_os("ALL_LUA").is_some() {
                ".lua"
            } else {
                "battle.lua"
            };
            if file.name.to_ascii_lowercase().ends_with(suffix) && file.data.starts_with(b"\x1bLua")
            {
                emit(file.file_name(), &file.data)?;
            }
        }
    }
    out.flush()?;
    Ok(())
}
