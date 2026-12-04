//! `tpf_list <binder>`: texture names in a binder's TPFs.
fn main() -> anyhow::Result<()> {
    let p = std::env::args().nth(1).unwrap();
    let raw = std::fs::read(&p)?;
    let raw = if raw.starts_with(b"DCX") {
        veyveytool_formats::dcx::decompress(&raw)?
    } else {
        raw
    };
    for f in veyveytool_formats::bnd::read(&raw)? {
        if f.name.to_lowercase().contains(".tpf") {
            for (n, d) in veyveytool_textures::tpf(&f.data)? {
                println!("{n} {}", d.len());
            }
        }
    }
    Ok(())
}
