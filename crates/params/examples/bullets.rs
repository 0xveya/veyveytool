//! `bullets <er regulation.bin> <bullet...>`: each bullet's attack, hit
//! radius and the bullets it creates, as `GameParams::bullet_tree` reads them.
use veyveytool_params::*;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let raw = std::fs::read(&a[0])?;
    let p = GameParams::from_binder(&decrypt_regulation(&raw, Layout::Er)?, Layout::Er)?;
    let ids = p.bullet_ids();
    let near: Vec<&i32> = ids
        .iter()
        .filter(|i| {
            (213_000..=214_000).contains(*i)
                || (2_130_000..=2_140_000).contains(*i)
                || (213_000_000..=214_000_000).contains(*i)
        })
        .take(12)
        .collect();
    println!(
        "{} bullet rows (table present: {}); around Margit: {near:?}",
        ids.len(),
        p.bullet_row(i32::MIN).is_some() || !ids.is_empty()
    );
    let files = veyveytool_formats::bnd::read(&decrypt_regulation(&raw, Layout::Er)?)?;
    for f in files
        .iter()
        .filter(|f| f.file_name().to_lowercase().contains("bullet"))
    {
        println!("binder file {:?} ({} bytes)", f.file_name(), f.data.len());
    }
    for id in &a[1..] {
        let id: i32 = id.parse()?;
        match p.bullet_row(id) {
            Some(row) => println!(
                "bullet {id}: row {} bytes, atk {:?}, hit bullet {:?}, interval bullet {:?}",
                row.len(),
                row.get(0..4)
                    .map(|b| i32::from_le_bytes(b.try_into().unwrap())),
                row.get(0x68..0x6c)
                    .map(|b| i32::from_le_bytes(b.try_into().unwrap())),
                row.get(0xac..0xb0)
                    .map(|b| i32::from_le_bytes(b.try_into().unwrap())),
            ),
            None => println!("bullet {id}: no row"),
        }
        for node in p.bullet_tree(id) {
            println!(
                "  {:>9} via {:?} atk {:?} bullet radius {}..{} atk radii {:?}",
                node.bullet,
                node.via,
                node.atk,
                node.radius,
                node.radius_max,
                node.hits.iter().map(|h| h.radius).collect::<Vec<_>>()
            );
        }
    }
    Ok(())
}
