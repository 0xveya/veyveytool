//! Render a model posed by an animation to PNGs:
//! `render_png <chrbnd> <anibnd> <anim id substring> <out prefix> [compendium anibnd]`.
use veyveytool_formats::{bnd, dcx};
use veyveytool_viewport::*;

fn files(path: &str) -> anyhow::Result<Vec<bnd::BinderFile>> {
    let raw = std::fs::read(path)?;
    let data = if raw.starts_with(b"DCX") {
        dcx::decompress(&raw)?
    } else {
        raw
    };
    bnd::read(&data)
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let chr = files(&a[0])?;
    let ani = files(&a[1])?;
    let extra = a.get(4).map(|p| files(p)).transpose()?.unwrap_or_default();
    let flver_file = chr
        .iter()
        .find(|f| {
            f.name.to_lowercase().ends_with(".flver") || f.name.to_lowercase().ends_with(".flv")
        })
        .expect("flver");
    let flver = Flver::parse(&flver_file.data)?;
    println!(
        "flver v{:#x}: {} bones, {} meshes, {} triangles",
        flver.version,
        flver.bones.len(),
        flver.meshes.len(),
        flver.triangle_count()
    );
    let comp = extra
        .iter()
        .chain(ani.iter())
        .find(|f| f.name.ends_with(".compendium"))
        .map(|f| f.data.clone());
    let skel = ani
        .iter()
        .find(|f| f.name.to_lowercase().ends_with("skeleton.hkx"))
        .expect("skeleton");
    let skeleton = veyveytool_havok::parse(&skel.data, comp.as_deref())?.skeleton;
    let anim_file = extra
        .iter()
        .chain(ani.iter())
        .find(|f| f.name.contains(&a[2]) && f.name.to_lowercase().ends_with(".hkx"))
        .expect("animation");
    let anim = veyveytool_havok::parse(&anim_file.data, comp.as_deref())?
        .animation
        .expect("anim");
    let mut rig = Rig::new(flver, skeleton);
    let mut dds = std::collections::HashMap::new();
    let tex_files: Vec<bnd::BinderFile> = match std::env::var("TEXBND") {
        Ok(p) => files(&p)?,
        Err(_) => Vec::new(),
    };
    for f in chr
        .iter()
        .chain(tex_files.iter())
        .filter(|f| f.name.to_lowercase().ends_with(".tpf"))
    {
        for (name, bytes) in veyveytool_textures::tpf(&f.data)? {
            dds.insert(name.to_lowercase(), bytes);
        }
    }
    let model = flver_file
        .name
        .rsplit(['\\', '/'])
        .next()
        .unwrap()
        .split('.')
        .next()
        .unwrap()
        .to_string();
    let t0 = std::time::Instant::now();
    println!(
        "textures: {} in packs, {} meshes textured in {:?}",
        dds.len(),
        rig.attach_textures(&dds, &model, 512),
        t0.elapsed()
    );
    println!(
        "mapped {} bones; anim {:.2}s",
        rig.mapped_bones(),
        anim.duration
    );
    let mut camera = Camera::fit(rig.bounds(&rig.default_masks()));
    let mut r = Renderer::new(640, 480);
    let hitboxes: Vec<HitShape> = std::env::var("HIT")
        .ok()
        .map(|h| {
            let v: Vec<f32> = h.split(',').map(|x| x.parse().unwrap()).collect();
            vec![HitShape {
                radius: v[0],
                dmy1: v[1] as i16,
                dmy2: v[2] as i16,
                color: [255, 60, 60],
                launch: 0.0,
            }]
        })
        .unwrap_or_default();
    let overlay = Overlay {
        hitboxes,
        player: Some((3.0, 30.0)),
        masks: std::env::var("MASKS")
            .map(|m| m.split(',').map(|x| x.parse().unwrap()).collect())
            .unwrap_or_else(|_| rig.default_masks()),
        ..Default::default()
    };
    let fracs: Vec<f32> = std::env::var("FRACS")
        .map(|f| f.split(',').map(|x| x.parse().unwrap()).collect())
        .unwrap_or(vec![0.0, 0.3, 0.5, 0.75, -1.0]);
    for (i, frac) in fracs.iter().enumerate() {
        let (anim_ref, t) = if *frac < 0.0 {
            (None, 0.0)
        } else {
            (Some(&anim), anim.duration * frac)
        };
        if *frac < 0.0 {
            camera.yaw = 0.6;
        }
        let start = std::time::Instant::now();
        let bones = rig.bones_at(anim_ref, t);
        r.draw(&rig, &bones, root_motion(anim_ref, t), &camera, &overlay);
        println!("frame {i} t={t:.2}: {:?}", start.elapsed());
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
