//! Decompile a Lua 5.0 chunk: `luadec <file.lua> [function-name]`.
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: luadec <file> [function]");
    let only = args.next();
    for f in veyveytool_luadec::decompile_chunk(&std::fs::read(path)?)? {
        if only.as_ref().is_some_and(|w| !f.name.contains(w.as_str())) {
            continue;
        }
        println!(
            "-- {} (line {}, {} blocks, attacks {:?})",
            f.name,
            f.line,
            f.graph.blocks.len(),
            f.attacks.iter().map(|a| a.animation).collect::<Vec<_>>()
        );
        println!("{}", f.source());
    }
    Ok(())
}
