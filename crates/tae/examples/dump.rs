//! Print the animations and events of a TAE or anibnd: `dump <file>`.
fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("usage: dump <anibnd|tae>");
    let data = std::fs::read(&path)?;
    let data = veyveytool_formats::dcx::decompress(&data)?;
    let taes: Vec<(String, Vec<u8>)> = if data.starts_with(b"TAE ") {
        vec![(path, data)]
    } else {
        veyveytool_formats::bnd::read(&data)?
            .into_iter()
            .filter(|f| f.name.to_lowercase().ends_with(".tae"))
            .map(|f| (f.name, f.data))
            .collect()
    };
    for (name, data) in taes {
        let tae = veyveytool_tae::parse(&data)?;
        println!(
            "{name}: id {} {:?} {} animations",
            tae.id,
            tae.flavor,
            tae.animations.len()
        );
        for anim in tae.animations.iter().filter(|a| {
            std::env::args()
                .nth(2)
                .is_none_or(|w| a.id.to_string() == w)
        }) {
            println!("  {} ({:.2}s)", anim.name(tae.flavor), anim.length());
            for e in anim.events.iter() {
                let (label, cat) = veyveytool_tae::describe(e, tae.flavor);
                println!(
                    "    {:>6.3}-{:<6.3} {:<4} {:?} {label}",
                    e.start, e.end, e.kind, cat
                );
            }
        }
    }
    Ok(())
}
