//! `model <game dir> <chr>`: load a model like the 3D pane does.
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let catalog = veyveytool_inspector::Catalog::open(std::path::Path::new(&a[0]))?;
    let model = catalog.model(a[1].trim_start_matches('c').parse()?)?;
    let textured = model.rig.textures.iter().filter(|t| t.is_some()).count();
    println!(
        "{}: {} meshes, {} textured, {} animations, params {}",
        model.source,
        model.rig.flver.meshes.len(),
        textured,
        model.animation_ids().count(),
        model.params.is_some()
    );
    for n in &model.notes {
        println!("note: {n}");
    }
    for (i, m) in model.rig.flver.meshes.iter().enumerate() {
        // Mean texel colour over the mesh's UVs (white = suspicious).
        let mean = model.rig.textures[i].as_ref().map(|t| {
            let mut acc = [0f32; 3];
            let n = m.vertices.len().max(1) as f32;
            for v in &m.vertices {
                let c = t.sample(v.uv[0], v.uv[1]);
                for k in 0..3 {
                    acc[k] += c[k] as f32 / n;
                }
            }
            acc.map(|x| x as u8)
        });
        if std::env::var_os("BRIEF").is_some() {
            println!(
                "mesh {i:2} {:<28} verts {:>6} mask {:?} mean {:?} mtd {}",
                m.material,
                m.vertices.len(),
                m.mask(),
                mean,
                m.mtd.rsplit(['\\', '/']).next().unwrap_or("")
            );
        } else {
            println!(
                "mesh {i} {} textured={} mtd={} textures={:?}",
                m.material,
                model.rig.textures[i].is_some(),
                m.mtd,
                m.textures
            );
        }
    }
    Ok(())
}
