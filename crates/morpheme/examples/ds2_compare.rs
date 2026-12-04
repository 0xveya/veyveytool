//! `ds2_compare <model .bnd> <anibnd>`: FLVER vs morpheme rig bind positions.
use veyveytool_formats::bnd;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let model = bnd::read(&std::fs::read(&a[0])?)?;
    let flv = model
        .iter()
        .find(|f| veyveytool_viewport::Flver::is(&f.data))
        .unwrap();
    let flver = veyveytool_viewport::Flver::parse(&flv.data)?;
    let ani = bnd::read(&std::fs::read(&a[1])?)?;
    let net =
        veyveytool_morpheme::network(&ani.iter().find(|f| f.name.ends_with(".nmb")).unwrap().data)?;
    let fw = flver.bind_pose();
    let s = &net.skeleton;
    let rw = s.world(&s.bones.iter().map(|b| b.reference).collect::<Vec<_>>());
    for (i, b) in s.bones.iter().enumerate().take(14) {
        let f = flver.bones.iter().position(|x| x.name == b.name);
        println!(
            "{:<22} rig {:?} q {:?} | flver {:?}",
            b.name,
            rw[i].w_axis.truncate(),
            b.reference.rotation,
            f.map(|f| fw[f].w_axis.truncate())
        );
    }
    Ok(())
}
