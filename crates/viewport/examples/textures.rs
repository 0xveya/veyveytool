//! `textures <chrbnd> [texbnd]`: material texture paths vs TPF names.
use veyveytool_formats::{bnd, dcx};
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let files = bnd::read(&dcx::decompress(&std::fs::read(&a[0])?)?)?;
    let flver = files
        .iter()
        .find(|f| f.name.to_lowercase().ends_with(".flver"))
        .unwrap();
    let flver = veyveytool_viewport::Flver::parse(&flver.data)?;
    for m in &flver.meshes {
        println!("mesh {:?}: {:?}", m.material, m.textures);
    }
    for f in files
        .iter()
        .filter(|f| f.name.to_lowercase().ends_with(".tpf"))
    {
        for (n, d) in veyveytool_textures::tpf(&f.data)? {
            println!("tpf {n} {} bytes", d.len());
        }
    }
    Ok(())
}
