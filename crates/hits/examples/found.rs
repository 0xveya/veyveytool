//! Prints what the import reads from a file or folder: `found PATH`.
use anyhow::{Context, Result};

fn main() -> Result<()> {
    let path = std::env::args().nth(1).context("which file or folder?")?;
    let found = veyveytool_hits::import::read(path.as_ref())?;
    for (index, set) in found.sets.iter().enumerate() {
        let (run, tally) = (&set.run, &set.tally);
        let mark = if found.current == Some(index) {
            "*"
        } else {
            ""
        };
        println!(
            "{mark}{}\t{}\tattempts {}\tbest {:?}\tnow {}\tat {}\tfarthest {:?}\ttime {}",
            run.name,
            run.game,
            tally.attempts,
            tally.best_hits(run),
            tally.hits(run),
            tally.position(run),
            tally.farthest(run),
            tally.now.time_ms,
        );
        for split in &run.splits {
            let (now, best) = (tally.mark(&split.key), tally.best_mark(&split.key));
            let best = best.unwrap_or_default();
            println!(
                "\t{}\t{}\t{:?}\t{} {} {}\t{} {} {}",
                split.group,
                split.name,
                split.flag,
                now.hits,
                now.way,
                now.ms,
                best.hits,
                best.way,
                best.ms,
            );
        }
    }
    for design in &found.designs {
        println!("design {} {:?} {}", design.name, design.feed, design.style);
    }
    println!("keys {:?}\nleft {:?}", found.keys, found.left);
    Ok(())
}
