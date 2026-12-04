//! `ds2_render <model .bnd> <anibnd> <clip id | list> <out.png>`: a contact
//! sheet of a Dark Souls II clip (5 moments and the bind pose).
use veyveytool_formats::{bnd, dcx};
use veyveytool_viewport::*;

fn read(path: &str) -> anyhow::Result<Vec<bnd::BinderFile>> {
    let raw = std::fs::read(path)?;
    let raw = if raw.starts_with(b"DCX") {
        dcx::decompress(&raw)?
    } else {
        raw
    };
    bnd::read(&raw)
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let ani = read(&a[1])?;
    if a[2] == "list" {
        for f in &ani {
            if let Some((id, name)) = veyveytool_morpheme::clip_id(&f.name) {
                println!("{id} {name}");
            }
        }
        return Ok(());
    }
    let model = read(&a[0])?;
    let flv = model.iter().find(|f| Flver::is(&f.data)).expect("flver");
    let flver = Flver::parse(&flv.data)?;
    let nmb = ani.iter().find(|f| f.name.ends_with(".nmb")).expect("nmb");
    let net = veyveytool_morpheme::network(&nmb.data)?;
    let want: u64 = a[2].parse()?;
    let clip = ani
        .iter()
        .find(|f| veyveytool_morpheme::clip_id(&f.name).is_some_and(|(id, _)| id == want))
        .expect("clip");
    let anim = veyveytool_morpheme::animation(&clip.data, &net)?;
    println!(
        "clip {} {:.2}s {} frames",
        clip.name,
        anim.duration,
        anim.frame_count()
    );
    let rig = Rig::new(flver, Some(net.skeleton.clone()));
    let cam = Camera::fit(rig.bounds(&[]));
    let (w, h) = (600usize, 700usize);
    let mut r = Renderer::new(w, h);
    let mut sheet = vec![0u8; w * 6 * h * 4];
    for (i, frac) in [0.0f32, 0.15, 0.3, 0.45, 0.6, -1.0].iter().enumerate() {
        let (an, t) = if *frac < 0.0 {
            (None, 0.0)
        } else {
            (Some(&anim), anim.duration * frac)
        };
        let bones = rig.bones_at(an, t);
        let mut c = cam;
        c.yaw = 0.9;
        c.distance = 3.2;
        c.pitch = 0.2;
        c.target = glam::Vec3::new(0.0, 0.9, 0.0);
        r.draw(
            &rig,
            &bones,
            root_motion(an, t),
            &c,
            &Overlay {
                grid: true,
                masks: rig.default_masks(),
                skeleton: std::env::var("SKEL").is_ok(),
                ..Default::default()
            },
        );
        for y in 0..h {
            for x in 0..w {
                let s = (y * w + x) * 4;
                let d = (y * w * 6 + i * w + x) * 4;
                let p = &r.color[s..s + 4];
                sheet[d..d + 4].copy_from_slice(&[p[2], p[1], p[0], 255]);
            }
        }
    }
    image::save_buffer(
        &a[3],
        &sheet,
        (w * 6) as u32,
        h as u32,
        image::ColorType::Rgba8,
    )?;
    Ok(())
}
