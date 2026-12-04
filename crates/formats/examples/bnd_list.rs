//! List the files in a binder: `bnd_list <file> [dump-name-substring]`.
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: bnd_list <file> [name]");
    let want = args.next();
    for file in veyveytool_formats::bnd::read(&std::fs::read(&path)?)? {
        match &want {
            Some(w) if file.name.contains(w.as_str()) => {
                std::fs::write(file.file_name(), &file.data)?;
                println!("wrote {}", file.file_name());
            }
            Some(_) => {}
            None => println!("{:>6} {:>8} {}", file.id, file.data.len(), file.name),
        }
    }
    Ok(())
}
