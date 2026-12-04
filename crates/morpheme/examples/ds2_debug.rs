//! `ds2_debug <anibnd> <clip id>`: bind vs first-frame locals per bone.
use veyveytool_formats::bnd;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let ani = bnd::read(&std::fs::read(&a[0])?)?;
    let net =
        veyveytool_morpheme::network(&ani.iter().find(|f| f.name.ends_with(".nmb")).unwrap().data)?;
    println!("channels {:?}", &net.channels[..net.channels.len().min(50)]);
    let want: u64 = a[1].parse()?;
    let clip = ani
        .iter()
        .find(|f| veyveytool_morpheme::clip_id(&f.name).is_some_and(|(id, _)| id == want))
        .unwrap();
    let anim = veyveytool_morpheme::animation(&clip.data, &net)?;
    let pose = anim.pose(&net.skeleton, 0.0);
    for (i, b) in net.skeleton.bones.iter().enumerate().take(16) {
        println!(
            "{:<18} bind t{:.3?} q{:.3?}\n{:<18} anim t{:.3?} q{:.3?}",
            b.name,
            b.reference.translation,
            b.reference.rotation,
            "",
            pose[i].translation,
            pose[i].rotation
        );
    }
    Ok(())
}
