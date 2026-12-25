//! How long decoding takes and how much memory it needs, for AVIF files:
//! `cargo run --release -p veyveytool-avif --example measure -- 44 *.avif`.
use anyhow::{Context, Result};
use std::{hint::black_box, time::Instant};
use veyveytool_avif::Avif;

/// The memory this process has in use, in KB.
fn memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    line.and_then(|line| line.split_whitespace().next()?.parse().ok())
        .unwrap_or(0)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let height = args.next().context("a height")?.parse()?;
    let mut avifs = Vec::new();
    for path in args {
        avifs.push(Avif::read(std::fs::read(&path)?).with_context(|| path)?);
    }

    let before = memory();
    let first = Instant::now();
    for avif in &avifs {
        black_box(avif.still(height)?);
    }
    let first = first.elapsed().as_secs_f64() * 1000. / avifs.len() as f64;

    let moving: Vec<_> = avifs.iter().filter(|avif| avif.moves()).collect();
    let mut playing = Vec::new();
    for avif in &moving {
        let mut frames = avif.frames(height)?;
        frames.next()?;
        playing.push(frames);
    }
    let (mut count, start) = (0, Instant::now());
    let mut longest = 0f64;
    for frames in &mut playing {
        for _ in 0..200 {
            let one = Instant::now();
            black_box(frames.next()?);
            longest = longest.max(one.elapsed().as_secs_f64() * 1000.);
            count += 1;
        }
    }
    let each = start.elapsed().as_secs_f64() * 1000. / f64::from(count.max(1));
    println!(
        "{} files, {} of them move: first frame {first:.3} ms, others {each:.3} ms (at most \
         {longest:.2}), {} KB for each that plays",
        avifs.len(),
        moving.len(),
        memory().saturating_sub(before) / playing.len().max(1) as u64,
    );
    Ok(())
}
