//! `sfx <game dir> [needle…]`: list the effect binders and, for each needle
//! (an effect id or part of a file name), the binder files that match.
//! `SFX_OUT=dir` also writes the matches there.
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let catalog = veyveytool_inspector::Catalog::open(std::path::Path::new(&a[0]))?;
    let src = catalog.source();
    for path in src.list("/sfx/") {
        let Ok(data) = src.read(&path) else { continue };
        let Ok(files) = veyveytool_formats::bnd::read(&data) else {
            println!("{path}: not a binder");
            continue;
        };
        let fxr = files.iter().filter(|f| f.name.ends_with(".fxr")).count();
        let mut kinds = std::collections::BTreeMap::<String, usize>::new();
        for f in &files {
            let ext = f.name.rsplit('.').next().unwrap_or("").to_lowercase();
            *kinds.entry(ext).or_default() += 1;
        }
        println!("{path}: {} files, {fxr} fxr, {kinds:?}", files.len());
        for f in &files {
            if a[1..].iter().any(|n| f.name.contains(n.as_str())) {
                println!("  {} ({} bytes)", f.name, f.data.len());
                if let Ok(dir) = std::env::var("SFX_OUT") {
                    let name = f.name.rsplit(['\\', '/']).next().unwrap_or(&f.name);
                    std::fs::write(std::path::Path::new(&dir).join(name), &f.data)?;
                }
                if f.name.ends_with(".ffxreslist") {
                    println!("    {:?}", String::from_utf8_lossy(&f.data));
                }
            }
        }
    }
    Ok(())
}
