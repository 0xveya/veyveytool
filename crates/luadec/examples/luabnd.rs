//! Decompile every script in the given luabnds and report failures, or with
//! `--extract <dir>` write the compiled scripts there: `luabnd <file>...`.
use std::path::{Path, PathBuf};

fn main() -> anyhow::Result<()> {
    let mut extract: Option<PathBuf> = None;
    let mut files = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--extract" {
            extract = args.next().map(PathBuf::from);
        } else {
            files.push(arg);
        }
    }
    anyhow::ensure!(
        !files.is_empty(),
        "usage: luabnd [--extract <dir>] <file>..."
    );
    let (mut ok, mut bad, mut functions, mut attacks) = (0, 0, 0, 0);
    for path in files {
        for file in veyveytool_formats::bnd::read(&std::fs::read(&path)?)? {
            if let Some(dir) = &extract {
                let binder = Path::new(&path).file_name().unwrap_or_default();
                let binder = binder.to_string_lossy();
                let dir = dir.join(binder.split('.').next().unwrap_or("binder"));
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join(file.file_name()), &file.data)?;
                continue;
            }
            if !file.name.ends_with(".lua") {
                continue;
            }
            let result =
                std::panic::catch_unwind(|| veyveytool_luadec::decompile_chunk(&file.data));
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
    }
    println!("{ok} scripts ok, {bad} failed, {functions} functions, {attacks} attack refs");
    Ok(())
}
