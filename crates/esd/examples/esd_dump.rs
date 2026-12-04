//! `esd_dump <file.esd>`: state groups, states and conditions as text.
fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("usage: esd_dump <file.esd>");
    let esd = veyveytool_esd::parse(&std::fs::read(path)?)?;
    println!("{:?}: {} state groups", esd.name, esd.groups.len());
    for (g, states) in &esd.groups {
        println!("group {g}: {} states", states.len());
        for (id, s) in states
            .iter()
            .take(std::env::var("ALL").map(|_| 9999).unwrap_or(6))
        {
            println!(
                "  state {id}: entry {:?}",
                s.entry
                    .iter()
                    .map(|c| format!(
                        "{}:{}({})",
                        c.bank,
                        c.id,
                        c.args
                            .iter()
                            .map(|a| veyveytool_esd::decompile(a))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
                    .collect::<Vec<_>>()
            );
            for c in &s.conditions {
                println!(
                    "    if {} -> {:?} ({} subs)",
                    veyveytool_esd::decompile(&c.evaluator),
                    c.target,
                    c.subconditions.len()
                );
            }
        }
    }
    Ok(())
}
