//! `matbin_dump <matbinbnd> <name filter>`: sampler kinds and paths of matching MATBINs.
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let raw = std::fs::read(&a[0])?;
    let raw = if raw.starts_with(b"DCX") {
        veyveytool_formats::dcx::decompress(&raw)?
    } else {
        raw
    };
    for f in veyveytool_formats::bnd::read(&raw)? {
        if !f.name.to_lowercase().contains(&a[1].to_lowercase()) {
            continue;
        }
        println!(
            "== {} -> picked {:?}",
            f.name,
            veyveytool_textures::matbin_albedo(&f.data)
        );
        for (kind, path) in veyveytool_textures::matbin_samplers(&f.data) {
            println!("   {kind:<50} {path}");
        }
    }
    Ok(())
}
