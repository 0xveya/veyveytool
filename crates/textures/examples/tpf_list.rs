//! `tpf_list <binder>`: texture names in a binder's TPFs.
fn main() -> anyhow::Result<()> {
    let p = std::env::args().nth(1).unwrap();
    for f in veyveytool_formats::bnd::read(&std::fs::read(&p)?)? {
        if f.name.to_lowercase().contains(".tpf") {
            for (n, d) in veyveytool_textures::tpf(&f.data)? {
                println!("{n} {}", d.len());
            }
        }
    }
    Ok(())
}
