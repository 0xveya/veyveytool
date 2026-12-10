//! End-to-end check + update outside the app:
//! `update <remote> <branch> <installed commit> <executable to replace>`.
//! The cache clone goes to the usual data directory (set XDG_DATA_HOME to sandbox it).
use veyveytool_update::{Provenance, Status, Step, check, update};

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let provenance = Provenance {
        kind: "source".into(),
        version: "0.1.0".into(),
        commit: a[2].clone(),
        dirty: false,
        remote: a[0].clone(),
        branch: a[1].clone(),
        source: Default::default(),
    };
    let status = check(&provenance, true)?;
    println!("{status:?}");
    let Status::Available {
        commit, changes, ..
    } = status
    else {
        return Ok(());
    };
    println!("{} new commits; building {commit}", changes.len());
    let installed = update(&provenance, &commit, a[3].as_ref(), &mut |step| {
        if let Step::Building { line, .. } = step
            && (line.contains("Compiling veyveytool ") || line.contains("Finished"))
        {
            println!("  {line}");
        }
    })?;
    println!("installed {}", installed.display());
    Ok(())
}
