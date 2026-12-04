//! `ds2_metrics <anibnd>`: how well animated rotations agree across clips.
//! For a bone that is unchanging in one clip and animated in another that
//! starts from the same stance, frame 0 of the animated one should be close.
use veyveytool_formats::{bnd, dcx};
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let raw = std::fs::read(&a[0])?;
    let raw = if raw.starts_with(b"DCX") {
        dcx::decompress(&raw)?
    } else {
        raw
    };
    let ani = bnd::read(&raw)?;
    let net =
        veyveytool_morpheme::network(&ani.iter().find(|f| f.name.ends_with(".nmb")).unwrap().data)?;
    let n = net.skeleton.bones.len();
    // Per clip: frame-0 local rotation per bone, and whether it was static.
    let mut clips = Vec::new();
    for f in ani.iter().filter(|f| f.name.ends_with(".nsa")) {
        let Ok(anim) = veyveytool_morpheme::animation(&f.data, &net) else {
            continue;
        };
        let Ok((st, dy)) = veyveytool_morpheme::rotation_channels(&f.data, &net) else {
            continue;
        };
        let veyveytool_havok::Tracks::Interleaved { transforms, frames } = &anim.tracks else {
            continue;
        };
        let first: Vec<glam::Quat> = transforms[..n].iter().map(|t| t.rotation).collect();
        let last: Vec<glam::Quat> = transforms[(frames - 1) * n..]
            .iter()
            .map(|t| t.rotation)
            .collect();
        clips.push((f.name.clone(), st, dy, first, last));
    }
    let angle = |a: glam::Quat, b: glam::Quat| a.dot(b).abs().min(1.0).acos().to_degrees() * 2.0;
    // Static value of each bone in some clip.
    let mut statics: Vec<Vec<glam::Quat>> = vec![Vec::new(); n];
    for (_, st, _, first, _) in &clips {
        for b in st {
            if *b < n {
                statics[*b].push(first[*b]);
            }
        }
    }
    let mut diffs = Vec::new();
    for (_, _, dy, first, _) in &clips {
        for b in dy {
            if *b < n && !statics[*b].is_empty() {
                // Closest static value of the bone across clips.
                let d = statics[*b]
                    .iter()
                    .map(|s| angle(*s, first[*b]))
                    .fold(f32::MAX, f32::min);
                diffs.push(d);
            }
        }
    }
    diffs.sort_by(f32::total_cmp);
    let pct = |p: f32| {
        diffs
            .get(((diffs.len() as f32 - 1.0) * p) as usize)
            .copied()
            .unwrap_or(f32::NAN)
    };
    println!(
        "{} clips, {} comparisons: median {:.1}°, p25 {:.1}°, p75 {:.1}°, under 10°: {:.0}%",
        clips.len(),
        diffs.len(),
        pct(0.5),
        pct(0.25),
        pct(0.75),
        100.0 * diffs.iter().filter(|d| **d < 10.0).count() as f32 / diffs.len().max(1) as f32
    );
    Ok(())
}
