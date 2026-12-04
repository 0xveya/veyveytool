//! `split_names <file.xxxbhd> <file.xxxbdt> [filter]`: entry names of a split binder.
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let files =
        veyveytool_formats::bnd::read_split(&std::fs::read(&a[0])?, &std::fs::read(&a[1])?)?;
    for f in files {
        if a.get(2)
            .is_none_or(|w| f.name.to_lowercase().contains(&w.to_lowercase()))
        {
            println!("{} {}", f.name, f.data.len());
        }
    }
    Ok(())
}
