//! `hits <dsr|ds3|er> <param file> <chr> <judge...>`
use veyveytool_params::*;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let layout = match a[0].as_str() {
        "dsr" => Layout::Ds1,
        "ds3" => Layout::Ds3,
        _ => Layout::Er,
    };
    let raw = std::fs::read(&a[1])?;
    let data = if layout == Layout::Ds1 {
        raw
    } else {
        decrypt_regulation(&raw, layout)?
    };
    let p = GameParams::from_binder(&data, layout)?;
    let chr: u32 = a[2].parse()?;
    let var = p.behavior_variation(chr);
    println!("variation {var}, draw mask {:?}", p.draw_mask(chr));
    for j in &a[3..] {
        println!("judge {j}: {:?}", p.behavior(var, j.parse()?));
    }
    Ok(())
}
