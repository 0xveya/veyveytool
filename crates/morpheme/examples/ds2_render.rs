//! `ds2_render <model .bnd> <anibnd> <clip id> <out prefix>`
use veyveytool_formats::bnd;
use veyveytool_viewport::*;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let model = bnd::read(&std::fs::read(&a[0])?)?;
    let flv = model.iter().find(|f| Flver::is(&f.data)).expect("flver");
    let flver = Flver::parse(&flv.data)?;
    let ani = bnd::read(&std::fs::read(&a[1])?)?;
    let nmb = ani.iter().find(|f| f.name.ends_with(".nmb")).expect("nmb");
    let net = veyveytool_morpheme::network(&nmb.data)?;
    println!(
        "rig {} bones, {} channels; flver {} bones",
        net.skeleton.bones.len(),
        net.channels.len(),
        flver.bones.len()
    );
    println!(
        "rig names: {:?}",
        net.skeleton
            .bones
            .iter()
            .take(8)
            .map(|b| (&b.name, b.parent, b.reference.translation))
            .collect::<Vec<_>>()
    );
    let want: u64 = a[2].parse()?;
    let clip = ani
        .iter()
        .find(|f| veyveytool_morpheme::clip_id(&f.name).is_some_and(|(id, _)| id == want))
        .expect("clip");
    let anim = veyveytool_morpheme::animation(&clip.data, &net)?;
    println!(
        "clip {} {:.2}s {} frames, root motion {:?}",
        clip.name,
        anim.duration,
        anim.frame_count(),
        anim.root_motion.as_ref().map(|r| r.samples.last())
    );
    let rig = Rig::new(
        flver,
        if std::env::var("NORIG").is_ok() {
            None
        } else {
            Some(net.skeleton.clone())
        },
    );
    println!("mapped {} bones", rig.mapped_bones());
    let mut cam = Camera::fit(rig.bounds(&[]));
    let mut r = Renderer::new(480, 360);
    for (i, frac) in [0.0f32, 0.3, 0.6, -1.0].iter().enumerate() {
        let (an, t) = if *frac < 0.0 {
            (None, 0.0)
        } else {
            (Some(&anim), anim.duration * frac)
        };
        if *frac < 0.0 {
            cam.yaw = 0.6;
        }
        let bones = rig.bones_at(an, t);
        r.draw(
            &rig,
            &bones,
            root_motion(an, t),
            &cam,
            &Overlay {
                player: Some((3.0, 0.0)),
                ..Default::default()
            },
        );
        let mut rgba = r.color.clone();
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        image::save_buffer(
            format!("{}{i}.png", a[3]),
            &rgba,
            r.width as u32,
            r.height as u32,
            image::ColorType::Rgba8,
        )?;
    }
    Ok(())
}
