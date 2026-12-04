//! `ds2_bones <model .bnd> <anibnd>`: FLVER bones the morpheme rig does not drive.
use veyveytool_formats::{bnd, dcx};
fn read(path: &str) -> anyhow::Result<Vec<bnd::BinderFile>> {
    let raw = std::fs::read(path)?;
    let raw = if raw.starts_with(b"DCX") {
        dcx::decompress(&raw)?
    } else {
        raw
    };
    bnd::read(&raw)
}
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let model = read(&a[0])?;
    let flver = veyveytool_viewport::Flver::parse(
        &model
            .iter()
            .find(|f| veyveytool_viewport::Flver::is(&f.data))
            .unwrap()
            .data,
    )?;
    let ani = read(&a[1])?;
    let net =
        veyveytool_morpheme::network(&ani.iter().find(|f| f.name.ends_with(".nmb")).unwrap().data)?;
    println!(
        "rig {} bones, flver {}",
        net.skeleton.bones.len(),
        flver.bones.len()
    );
    for (i, b) in flver.bones.iter().enumerate() {
        let mapped = net.skeleton.find(&b.name).is_some();
        let parent = flver
            .bones
            .get(b.parent as usize)
            .map(|p| p.name.as_str())
            .unwrap_or("-");
        println!(
            "{i:3} {:<24} parent {:<20} {}",
            b.name,
            parent,
            if mapped { "rig" } else { "FLVER ONLY" }
        );
    }
    if let Some(clip) = a.get(2).and_then(|c| c.parse::<u64>().ok()) {
        let f = ani
            .iter()
            .find(|f| veyveytool_morpheme::clip_id(&f.name).is_some_and(|(id, _)| id == clip))
            .unwrap();
        let anim = veyveytool_morpheme::animation(&f.data, &net)?;
        let rig = veyveytool_viewport::Rig::new(flver.clone(), Some(net.skeleton.clone()));
        let bones = rig.bones_at(Some(&anim), anim.duration * 0.6);
        let skin = rig.skin(&bones);
        for (mi, m) in rig.flver.meshes.iter().enumerate() {
            let (mut lo, mut hi) = (glam::Vec3::splat(1e9), glam::Vec3::splat(-1e9));
            let mut zero = 0;
            let mut used = std::collections::BTreeSet::new();
            for v in &m.vertices {
                let p = v.position.extend(1.0);
                let mut acc = glam::Vec4::ZERO;
                let mut t = 0.0;
                for k in 0..4 {
                    if v.weights[k] > 0.0 {
                        used.insert(v.bones[k]);
                        if let Some(s) = skin.get(v.bones[k] as usize) {
                            acc += *s * p * v.weights[k];
                            t += v.weights[k];
                        }
                    }
                }
                let q = if t > 0.0 {
                    acc.truncate() / t
                } else {
                    zero += 1;
                    v.position
                };
                lo = lo.min(q);
                hi = hi.max(q);
            }
            let mut per: std::collections::BTreeMap<u16, usize> = Default::default();
            for v in &m.vertices {
                for k in 0..4 {
                    if v.weights[k] > 0.0 {
                        *per.entry(v.bones[k]).or_default() += 1;
                    }
                }
            }
            let top: Vec<String> = per
                .iter()
                .map(|(b, n)| format!("{}:{n}", rig.flver.bones[*b as usize].name))
                .collect();
            println!("   weights {top:?}");
            let names: Vec<&str> = used
                .iter()
                .take(8)
                .map(|b| {
                    rig.flver
                        .bones
                        .get(*b as usize)
                        .map(|x| x.name.as_str())
                        .unwrap_or("?")
                })
                .collect();
            println!(
                "mesh {mi} {} verts {} zero-weight {zero} size {:?} default {} bones {names:?}",
                m.material,
                m.vertices.len(),
                hi - lo,
                m.default_bone
            );
        }
    }
    Ok(())
}
