//! Attack events (type 1) and their behavior judge ids: `judges <anibnd> <anim id>`.
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let data = veyveytool_formats::dcx::decompress(&std::fs::read(&a[0])?)?;
    let want: u64 = a[1].parse()?;
    for f in veyveytool_formats::bnd::read(&data)?
        .into_iter()
        .filter(|f| f.name.to_lowercase().ends_with(".tae"))
    {
        let tae = veyveytool_tae::parse(&f.data)?;
        for anim in tae.animations.iter().filter(|x| x.id == want) {
            for e in anim.events.iter().filter(|e| e.kind == 1 || e.kind == 2) {
                println!(
                    "type {} {:.2}-{:.2}s judge {:?}",
                    e.kind,
                    e.start,
                    e.end,
                    e.param_i32(2)
                );
            }
        }
    }
    Ok(())
}
