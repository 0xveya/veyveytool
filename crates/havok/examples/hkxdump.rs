//! Summarize an `.hkx`: `hkxdump <file> [compendium] [time]`.
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = std::fs::read(&args[0])?;
    let comp = args
        .get(1)
        .filter(|a| a.ends_with(".compendium"))
        .map(std::fs::read)
        .transpose()?;
    let hkx = veyveytool_havok::parse(&data, comp.as_deref())?;
    if let Some(s) = &hkx.skeleton {
        println!("skeleton {} with {} bones", s.name, s.bones.len());
        for (i, b) in s.bones.iter().enumerate().take(12) {
            println!(
                "  {i:>3} {:<24} parent {:>3} t {:?}",
                b.name, b.parent, b.reference.translation
            );
        }
    }
    if let Some(a) = &hkx.animation {
        println!(
            "animation {:.3}s, {} frames, {} tracks, {} mapped, additive {}, root motion {:?}",
            a.duration,
            a.frame_count(),
            a.track_count,
            a.track_to_bone.len(),
            a.additive,
            a.root_motion.as_ref().map(|r| (
                r.samples.len(),
                r.duration,
                r.samples
                    .iter()
                    .step_by(10)
                    .map(|s| (s.z * 100.0).round() / 100.0)
                    .collect::<Vec<_>>()
            ))
        );
    }
    Ok(())
}
