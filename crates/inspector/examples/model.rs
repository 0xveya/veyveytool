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
    Ok(())
}
