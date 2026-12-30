//! Decode the files side by side for two loops. Repeat a path to measure
//! multiple independent copies of the same emote.
use anyhow::{Context, Result, ensure};
use std::{hint::black_box, time::Instant};
use veyveytool_avif::Avif;

/// Linux reports the resident set and its high water mark in KiB.
fn memory(field: &str) -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let value = status.lines().find_map(|line| line.strip_prefix(field))?;
    value.split_whitespace().next()?.parse().ok()
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let height = args.next().context("a height")?.parse()?;
    let before = memory("VmRSS:");
    let mut avifs = Vec::new();
    for path in args {
        avifs.push(Avif::read(std::fs::read(&path)?).with_context(|| path)?);
    }
    ensure!(!avifs.is_empty(), "expected at least one AVIF file");
    let start = Instant::now();
    let mut shown = avifs
        .iter()
        .map(|file| file.still(height))
        .collect::<Result<Vec<_>>>()?;
    let first = start.elapsed().as_secs_f64() * 1e6 / avifs.len() as f64;
    println!("{} files, first picture {first:.1} µs", avifs.len());

    let mut playing = Vec::new();
    for (file, frame) in avifs.iter().zip(&mut shown) {
        if file.moves() {
            playing.push((file.frames(height)?, file.count(), &mut frame.pixels));
        }
    }
    let longest = playing
        .iter()
        .map(|(_, count, _)| *count)
        .max()
        .unwrap_or(0);
    if longest != 0 {
        for pass in 1..=2 {
            let start = Instant::now();
            let mut decoded = 0;
            for index in 0..longest {
                for (frames, count, pixels) in &mut playing {
                    if index < *count {
                        frames.next_into(pixels)?;
                        black_box(&**pixels);
                        decoded += 1;
                    }
                }
            }
            let each = start.elapsed().as_secs_f64() * 1e6 / f64::from(decoded);
            println!("loop {pass}, {decoded} frames, {each:.2} µs/frame");
        }
    }
    if let (Some(before), Some(now), Some(peak)) = (before, memory("VmRSS:"), memory("VmHWM:")) {
        let held = now.saturating_sub(before) * 1024 / avifs.len() as u64;
        println!("{held} resident bytes/file, process peak {peak} KiB");
    }
    black_box((&avifs, &shown));
    Ok(())
}
