//! CPU vs GPU mesh pass on a real model: same frame both ways, timing and a
//! pixel comparison. `compare <chrbnd> <anibnd> <anim> <out prefix> [width height frames]`
//! (`ZONES=1` adds act zones on the ground).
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

fn save(path: &str, bgra: &[u8], w: usize, h: usize) -> anyhow::Result<()> {
    let mut rgba = bgra.to_vec();
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    image::save_buffer(path, &rgba, w as u32, h as u32, image::ColorType::Rgba8)?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (w, h): (usize, usize) = (
        a.get(4).map_or(Ok(1920), |s| s.parse())?,
        a.get(5).map_or(Ok(1080), |s| s.parse())?,
    );
    let frames: usize = a.get(6).map_or(Ok(60), |s| s.parse())?;
    let chr = files(&a[0])?;
    let ani = files(&a[1])?;
    let flver = Flver::parse(
        &chr.iter()
            .find(|f| f.name.to_lowercase().ends_with(".flver"))
            .expect("flver")
            .data,
    )?;
    let skeleton = ani
        .iter()
        .find(|f| f.name.to_lowercase().ends_with("skeleton.hkx"))
        .map(|f| veyveytool_havok::parse(&f.data, None))
        .transpose()?
        .and_then(|h| h.skeleton);
    let anim = ani
        .iter()
        .find(|f| f.name.contains(&a[2]) && f.name.to_lowercase().ends_with(".hkx"))
        .map(|f| veyveytool_havok::parse(&f.data, None))
        .transpose()?
        .and_then(|h| h.animation)
        .expect("animation");
    let mut rig = Rig::new(flver, skeleton);
    let mut dds = std::collections::HashMap::new();
    for f in chr
        .iter()
        .filter(|f| f.name.to_lowercase().ends_with(".tpf"))
    {
        for (name, bytes) in veyveytool_textures::tpf(&f.data)? {
            dds.insert(name.to_lowercase(), bytes);
        }
    }
    let model = std::path::Path::new(&a[0])
        .file_name()
        .unwrap()
        .to_string_lossy()
        .split('.')
        .next()
        .unwrap()
        .to_string();
    rig.attach_textures(&dds, &model, 1024);
    let camera = Camera::fit(rig.bounds(&rig.default_masks()));
    let overlay = Overlay {
        player: Some((3.0, 30.0)),
        masks: rig.default_masks(),
        // ZONES=1: two act zones on the ground (a full ring and a front sector).
        zones: if std::env::var("ZONES").is_ok() {
            vec![
                GroundZone {
                    from: 0.0,
                    to: 8.0,
                    start: 0.0,
                    end: 0.0,
                    strength: 0.3,
                },
                GroundZone {
                    from: 2.0,
                    to: 5.0,
                    start: 300.0,
                    end: 60.0,
                    strength: 1.0,
                },
            ]
        } else {
            Vec::new()
        },
        ..Default::default()
    };
    let mut gpu = veyveytool_gpu::Gpu::new()?;
    println!("GPU: {}", gpu.adapter());
    let mut cpu = Renderer::new(w, h);
    let mut mixed = Renderer::new(w, h);
    let t = anim.duration * 0.4;
    let bones = rig.bones_at(Some(&anim), t);
    let root = root_motion(Some(&anim), t);
    let scene = Scene {
        rig: &rig,
        bones: &bones,
        root,
        camera: &camera,
        overlay: &overlay,
    };
    // Warm-up, then time each path.
    cpu.draw(&rig, &bones, root, &camera, &overlay);
    let _ = gpu.meshes(&scene, w as u32, h as u32)?;
    let start = std::time::Instant::now();
    for _ in 0..frames {
        cpu.draw(&rig, &bones, root, &camera, &overlay);
    }
    let cpu_ms = start.elapsed().as_secs_f64() * 1e3 / frames as f64;
    let start = std::time::Instant::now();
    for _ in 0..frames {
        let (color, depth) = gpu.meshes(&scene, w as u32, h as u32)?;
        let meshes = MeshPass {
            color: &color,
            depth: &depth,
            ghost: None,
        };
        mixed.draw_over(&scene, meshes);
    }
    let gpu_ms = start.elapsed().as_secs_f64() * 1e3 / frames as f64;
    // Where the GPU path's time goes.
    let (mut pass, mut over) = (0.0, 0.0);
    for _ in 0..frames {
        let t0 = std::time::Instant::now();
        let (color, depth) = gpu.meshes(&scene, w as u32, h as u32)?;
        let t1 = std::time::Instant::now();
        let meshes = MeshPass {
            color: &color,
            depth: &depth,
            ghost: None,
        };
        mixed.draw_over(&scene, meshes);
        pass += (t1 - t0).as_secs_f64();
        over += t1.elapsed().as_secs_f64();
    }
    println!(
        "  GPU pass incl. readback {:.2} ms, CPU overlays {:.2} ms",
        pass * 1e3 / frames as f64,
        over * 1e3 / frames as f64
    );
    let differing = cpu
        .color
        .as_chunks::<4>()
        .0
        .iter()
        .zip(mixed.color.as_chunks::<4>().0)
        .filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| p.abs_diff(*q) > 24))
        .count();
    println!(
        "{w}x{h}, {frames} frames: CPU {cpu_ms:.2} ms/frame, GPU+overlays {gpu_ms:.2} ms/frame; {:.2}% of pixels differ by more than 24/255",
        differing as f64 * 100.0 / (w * h) as f64
    );
    save(&format!("{}cpu.png", a[3]), &cpu.color, w, h)?;
    save(&format!("{}gpu.png", a[3]), &mixed.color, w, h)?;
    Ok(())
}
