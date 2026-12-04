//! `split_list <binder with .xxxbhd> <bdt>`
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let files = veyveytool_formats::bnd::read(&std::fs::read(&a[0])?)?;
    let header = files
        .iter()
        .find(|f| f.name.to_lowercase().contains("bhd"))
        .expect("bhd");
    println!(
        "header {} bytes: {:?}",
        header.data.len(),
        String::from_utf8_lossy(&header.data[..16.min(header.data.len())])
    );
    for f in veyveytool_formats::bnd::read_split(&header.data, &std::fs::read(&a[1])?)? {
        println!(
            "{} {} {:?}",
            f.id,
            f.name,
            String::from_utf8_lossy(&f.data[..4])
        );
    }
    Ok(())
}
