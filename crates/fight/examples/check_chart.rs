//! Emit one chart per battle script, for comparison with independent sources.
//! Pass raw Lua chunks or binders. STARTED is an optional animation → effects JSON file.
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use veyveytool_fight::{Fight, Situation, chart::Chart};
use veyveytool_luadec::decompile_chunk;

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
        chart.tie_signals(&started);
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
                        sit.numbers = (0..10).map(|k| (k, (next() % 8) as f64)).collect();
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
            if file.name.to_ascii_lowercase().ends_with("battle.lua") {
                emit(file.file_name(), &file.data)?;
            }
        }
    }
    out.flush()?;
    Ok(())
}
