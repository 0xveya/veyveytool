//! Pictures and GIFs of an enemy's animations (`veyveytool inspect --render`
//! and `--gif`).
use anyhow::{Context, Result};
use veyveytool_inspector::Catalog;

/// An act's attack chain as the app's Copy GIF renders it.
pub(super) fn render_gif(
    catalog: &veyveytool_inspector::Catalog,
    data: &veyveytool_inspector::EnemyData,
    animations: &[u64],
    out: &std::path::Path,
) -> Result<()> {
    use veyveytool_inspector::model::{Camera, GroundZone, Overlay};
    let model = catalog.model(data.enemy.chr)?;
    let rings = vec![2.0, 4.0, 6.0];
    // The act whose attack this is, and where the boss can pick it.
    let mut zones = Vec::new();
    let anim = u32::try_from(animations[0] % 1_000_000).unwrap_or(0);
    for (index, script) in data.scripts.iter().enumerate() {
        let fight = veyveytool_inspector::Fight::new(&script.functions);
        let tree = match &script.states {
            Some(_) => data.state_fight(index),
            None => (fight.has_activate()).then(|| fight.tree(&data.at_the_start())),
        };
        let Some(tree) = tree else {
            continue;
        };
        if let Some(act) = tree.act_for_animation(anim) {
            println!("  Act {act:02}");
            zones = tree
                .zones(act)
                .into_iter()
                .map(|z| GroundZone {
                    from: z.from,
                    to: z.to.unwrap_or(6.0f32.max(z.from + 4.0)),
                    start: z.start,
                    end: z.end,
                    strength: z.chance as f32,
                })
                .collect();
            zones.sort_by(|a, b| a.strength.total_cmp(&b.strength));
            break;
        }
    }
    let effects = load_effects(catalog, data, &model);
    let settings = veyveytool_thumbnails::export::Settings {
        effects: Some(std::sync::Arc::new(effects)),
        animations: animations.to_vec(),
        camera: Camera::fit(model.rig.bounds(model.parts(data))),
        overlay: Overlay {
            player: Some((3.0, 0.0)),
            rings,
            masks: model.parts(data).to_vec(),
            zones,
            distance_labels: true,
            angle_guides: true,
            ..Overlay::default()
        },
        follow: true,
        show_hitboxes: true,
        height: 360,
    };
    let zones = settings.overlay.zones.len();
    let artifact = veyveytool_thumbnails::export::render(
        &model,
        data,
        &settings,
        out,
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )?;
    println!(
        "wrote {} ({} frames in {:.2}s, {zones} zones, {} KiB)",
        artifact.path.display(),
        artifact.frames,
        artifact.elapsed.as_secs_f64(),
        artifact.gif.len() / 1024
    );
    Ok(())
}

/// The enemy's effects (Elden Ring), with a line saying what was found.
fn load_effects(
    catalog: &Catalog,
    data: &veyveytool_inspector::EnemyData,
    model: &veyveytool_inspector::model::Model,
) -> veyveytool_inspector::effects::Effects {
    let events = data
        .tae
        .iter()
        .flat_map(|t| t.animations.iter())
        .flat_map(|a| a.events.iter());
    let ids = model.effect_ids(events, data.enemy.behavior_variation);
    let started = std::time::Instant::now();
    let effects = catalog.effects(data.enemy.chr, &ids).unwrap_or_else(|e| {
        println!("  effects: {e:#}");
        Default::default()
    });
    if !ids.is_empty() {
        println!(
            "  effects: {} of {} used, {} with references, {} textures in {:.2}s",
            ids.iter().filter(|id| effects.fxr.contains_key(id)).count(),
            ids.len(),
            effects.fxr.len(),
            effects.textures.len(),
            started.elapsed().as_secs_f64()
        );
        for note in effects.notes.iter().take(5) {
            println!("  note: {note}");
        }
    }
    effects
}

/// Eight moments of an animation side by side, as the 3D view draws them.
pub(super) fn render_sheet(
    catalog: &Catalog,
    data: &veyveytool_inspector::EnemyData,
    id: u64,
    out: &std::path::Path,
) -> Result<()> {
    use veyveytool_inspector::model::{Camera, Overlay, Renderer, Target, player_position};
    let model = catalog.model(data.enemy.chr)?;
    let anim = model
        .animation(data.motion(id))?
        .with_context(|| format!("no animation {id}"))?;
    let events = data
        .tae
        .as_ref()
        .and_then(|t| t.animations.iter().find(|a| a.id == id))
        .map(|a| a.events.clone())
        .unwrap_or_default();
    let masks = model.parts(data).to_vec();
    let bounds = model.rig.bounds(&masks);
    println!(
        "  {} meshes, {} textured, bounds {:?}",
        model.rig.flver.meshes.len(),
        model.rig.textures.iter().filter(|t| t.is_some()).count(),
        bounds
    );
    let camera = Camera::fit(bounds);
    let (w, h) = (480usize, 360usize);
    let mut sheet = vec![0u8; w * 4 * h * 2 * 4];
    let mut r = Renderer::new(w, h);
    let mut frames = veyveytool_thumbnails::Frames::new("Contact sheet");
    let effects = load_effects(catalog, data, &model);
    // Moments with hitboxes first (middle of each attack window, just after
    // each bullet spawns), then evenly spread ones.
    let flavor = data
        .tae
        .as_ref()
        .map(|t| t.flavor)
        .unwrap_or(veyveytool_inspector::Flavor::Ds3);
    let mut times: Vec<f32> = events
        .iter()
        .filter(|e| {
            matches!(
                veyveytool_inspector::describe(e, flavor).1,
                veyveytool_inspector::Category::Hitbox | veyveytool_inspector::Category::Projectile
            )
        })
        .map(|e| {
            if veyveytool_inspector::describe(e, flavor).1
                == veyveytool_inspector::Category::Projectile
            {
                e.start + 0.15
            } else {
                (e.start + e.end.min(anim.duration)) / 2.0
            }
        })
        .filter(|t| *t <= anim.duration)
        .collect();
    times.dedup_by(|a, b| (*a - *b).abs() < 0.1);
    times.truncate(5);
    let mut i = 0;
    while times.len() < 8 {
        times.push(anim.duration * i as f32 / 7.0);
        i += 1;
    }
    times.sort_by(f32::total_cmp);
    for (i, time) in times.into_iter().enumerate() {
        let active = model.active_at(
            &events,
            Some(&anim),
            time,
            data.enemy.behavior_variation,
            Target::At(player_position(3.0, 0.0)),
            Some(&effects),
        );
        let (hitboxes, labels) = (active.hitboxes, active.labels);
        let overlay = Overlay {
            player: Some((3.0, 0.0)),
            rings: vec![2.0, 4.0, 6.0],
            masks: masks.clone(),
            hitboxes,
            blasts: active.blasts,
            sprites: active.sprites,
            sprite_textures: veyveytool_inspector::model::SpriteTextures(effects.textures.clone()),
            ..Overlay::default()
        };
        veyveytool_thumbnails::draw_frame(
            &mut frames,
            &mut r,
            &model,
            Some(&anim),
            time,
            &camera,
            &overlay,
        );
        if overlay.sprites.is_empty() {
            println!("  t={time:.2}s {}", labels.join(", "));
        } else {
            println!(
                "  t={time:.2}s {} · {} particles",
                labels.join(", "),
                overlay.sprites.len()
            );
        }
        let (cx, cy) = (i % 4, i / 4);
        for y in 0..h {
            for x in 0..w {
                let s = (y * w + x) * 4;
                let d = ((cy * h + y) * w * 4 + cx * w + x) * 4;
                let px = &r.color[s..s + 4];
                sheet[d..d + 4].copy_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
    }
    image::save_buffer(
        out,
        &sheet,
        (w * 4) as u32,
        (h * 2) as u32,
        image::ColorType::Rgba8,
    )?;
    Ok(())
}
