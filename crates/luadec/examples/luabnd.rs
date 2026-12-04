//! Decompile every script in a luabnd and report failures: `luabnd <file>`.
fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("usage: luabnd <file>");
    let (mut ok, mut bad, mut functions, mut attacks) = (0, 0, 0, 0);
    for file in veyveytool_formats::bnd::read(&std::fs::read(path)?)? {
        if !file.name.ends_with(".lua") {
            continue;
        }
        let result = std::panic::catch_unwind(|| veyveytool_luadec::decompile_chunk(&file.data));
        match result {
            Ok(Ok(views)) => {
                ok += 1;
                functions += views.len();
                attacks += views.iter().map(|v| v.attacks.len()).sum::<usize>();
                for v in &views {
                    let _ = v.source();
                }
            }
            Ok(Err(e)) => {
                bad += 1;
                println!("{}: {e:#}", file.file_name());
            }
            Err(_) => {
                bad += 1;
                println!("{}: panicked", file.file_name());
            }
        }
    }
    println!("{ok} scripts ok, {bad} failed, {functions} functions, {attacks} attack refs");
    Ok(())
}
