//! `bullets <er regulation.bin> <bullet...>`: each bullet's flight and blast
//! fields and the bullets it creates, as `GameParams::bullet_tree` reads them.
use veyveytool_params::*;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let raw = std::fs::read(&a[0])?;
    let p = GameParams::from_binder(&decrypt_regulation(&raw, Layout::Er)?, Layout::Er)?;
    for id in &a[1..] {
        let id: i32 = id.parse()?;
        println!("bullet {id}");
        for node in p.bullet_tree(id) {
            let raw = p.bullet_row(node.bullet).unwrap_or_default();
            let f = |at: usize| {
                raw.get(at..at + 4)
                    .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                    .unwrap_or(f32::NAN)
            };
            let h = |at: usize| {
                raw.get(at..at + 2)
                    .map(|b| i16::from_le_bytes(b.try_into().unwrap()))
                    .unwrap_or(0)
            };
            println!(
                "  {:>9} via {:?} parent {:?} atk {:?} {:?} r {}..{} atk radii {:?}\n            life {} dist {} interval {} v {}..{} accel {} spread {} expDelay {} numShoot {} angle {} angleInterval {} xInterval {}",
                node.bullet,
                node.via,
                node.parent,
                node.atk,
                node.element,
                node.radius,
                node.radius_max,
                node.hits.iter().map(|h| h.radius).collect::<Vec<_>>(),
                f(0x10),
                f(0x14),
                f(0x18),
                f(0x28),
                f(0x34),
                f(0x3C),
                f(0x4C),
                f(0x50),
                h(0x80),
                h(0x84),
                h(0x86),
                h(0x88),
            );
        }
    }
    Ok(())
}
