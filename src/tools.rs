//! Command-line access to the inspector and strategy notes.
#![cfg(feature = "inspector")]
use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use std::path::{Path, PathBuf};
use veyveytool_inspector::{Catalog, Title};

#[derive(Args)]
pub struct Inspect {
    /// Game: dsr, ds2, ds3, sekiro, er (or a game folder).
    pub game: String,
    /// Boss or enemy: model id (`c2240`) or part of a name. Omit to list.
    pub enemy: Option<String>,
    /// List every model, not only bosses.
    #[arg(long)]
    pub all: bool,
    /// Print pseudo-Lua for every AI function.
    #[arg(long)]
    pub source: bool,
    /// Print the events of one animation (e.g. 3000).
    #[arg(long)]
    pub animation: Option<u64>,
    /// Machine-readable output.
    #[arg(long)]
    pub json: bool,
    /// Load every boss (or every model with --all) like the app does: AI,
    /// fight odds, 3D model, textures, an attack animation and its
    /// hitboxes; print one line each and a summary.
    #[arg(long)]
    pub check: bool,
    /// Print the fight tree (phases, sides, distances, acts) of every
    /// battle script, as the app's flowchart shows it.
    #[arg(long)]
    pub tree: bool,
    /// Copy one game file out of the archives (`/morpheme4/chr/c3330.anibnd.dcx`)
    /// to `--out` or the current folder; a path ending in `/` lists files.
    #[arg(long)]
    pub extract: Option<String>,
    /// Render this animation to a PNG contact sheet (8 moments, textures,
    /// hitboxes, follow camera) at `--out` (default `c<chr>-a<anim>.png`).
    #[cfg(feature = "viewer3d")]
    #[arg(long)]
    pub render: Option<u64>,
    /// Render these animations (comma-separated, in order) as an animated GIF
    /// like Copy GIF does (hitboxes, the act's ranges on the ground, follow
    /// camera) at `--out` (default `c<chr>-a<anim>.gif`).
    #[cfg(feature = "viewer3d")]
    #[arg(long, value_delimiter = ',')]
    pub gif: Vec<u64>,
    #[arg(long)]
    pub out: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum NotesAction {
    /// Write notes (one game, or all) to a JSON bundle with images embedded.
    Export {
        #[arg(long)]
        game: Option<String>,
        output: PathBuf,
    },
    /// Merge a bundle written by `notes export` or the app.
    Import { input: PathBuf },
    /// Print notes for a game or boss.
    List { game: String, enemy: Option<String> },
}

/// Open the catalog of `game` (a short id or a folder).
pub fn catalog(game: &str) -> Result<Catalog> {
    let path = PathBuf::from(game);
    if path.is_dir() {
        return Catalog::open(&path);
    }
    let mut title = Title::from_short(game).with_context(|| format!("unknown game {game:?}"))?;
    let config: veyveytool_inspector::InstallationConfig =
        veyveytool_core::config::load("installations.toml")?;
    anyhow::ensure!(
        config.version == 1,
        "Unsupported installations.toml version {}",
        config.version
    );
    title = config
        .active
        .get(if title == Title::DarkSoulsPtde {
            "dsr"
        } else {
            title.short()
        })
        .copied()
        .unwrap_or(title);
    let mut discovery = veyveytool_inspector::discover();
    config.merge(&mut discovery);
    let install = config.choose(&discovery, title)?;
    veyveytool_inspector::validate(title, &install.root)?;
    Catalog::open_as(title, &install.root)
}

/// One boss through every loader; returns the line and whether it failed.
fn check_enemy(catalog: &Catalog, enemy: &veyveytool_inspector::Enemy) -> (String, bool) {
    let mut parts = vec![format!("{:<36}", enemy.label())];
    let mut failed = false;
    let data = match catalog.load_encounter(enemy.id) {
        Ok(d) => d,
        Err(e) => return (format!("{} load error: {e:#}", parts[0]), true),
    };
    let errors = data.scripts.iter().filter(|s| s.error.is_some()).count();
    failed |= errors > 0;
    parts.push(format!(
        "scripts {} ({} errors)",
        data.scripts.len(),
        errors
    ));
    let fights: Vec<_> = data
        .scripts
        .iter()
        .map(|s| veyveytool_inspector::Fight::new(&s.functions))
        .filter(|f| f.has_activate())
        .collect();
    let odds = fights
        .first()
        .map(|f| {
            f.odds(&veyveytool_inspector::Situation::default())
                .acts
                .len()
        })
        .unwrap_or(0);
    parts.push(format!("fight acts@3m {odds}"));
    #[cfg(feature = "viewer3d")]
    match catalog.model(enemy.chr) {
        Ok(model) => {
            let textured = model.rig.textures.iter().filter(|t| t.is_some()).count();
            let anims = model.animation_ids().count();
            parts.push(format!(
                "model {}/{} textured, {} anims",
                textured,
                model.rig.flver.meshes.len(),
                anims
            ));
            // The first AI attack with a playable animation and its hits.
            let attacks = data.attacks();
            let anim = attacks
                .keys()
                .map(|a| u64::from(*a))
                .find(|a| model.has_animation(*a));
            if let Some(id) = anim {
                match model.animation(id) {
                    Ok(Some(a)) => {
                        let hits = data
                            .tae
                            .as_ref()
                            .and_then(|t| t.animations.iter().find(|x| x.id == id))
                            .map(|x| {
                                x.events
                                    .iter()
                                    .filter(|e| e.kind == 1)
                                    .filter_map(|e| e.param_i32(2))
                                    .filter_map(|j| {
                                        model
                                            .params
                                            .as_ref()?
                                            .0
                                            .behavior(data.enemy.behavior_variation?, j)
                                    })
                                    .map(|b| match b {
                                        veyveytool_inspector::model::Behavior::Attack {
                                            hits,
                                            ..
                                        } => hits.len(),
                                        _ => 0,
                                    })
                                    .sum::<usize>()
                            })
                            .unwrap_or(0);
                        parts.push(format!("a{id} {:.1}s, {hits} hits", a.duration));
                    }
                    Ok(None) => parts.push(format!("a{id} empty")),
                    Err(e) => {
                        failed = true;
                        parts.push(format!("a{id} error: {e:#}"));
                    }
                }
            }
        }
        Err(e) => {
            // Human-type enemies are assembled from equipment parts and
            // have no chrbnd of their own.
            let parts_built = format!("{e:#}").contains("not found");
            failed |= catalog.title != Title::DarkSouls2Scholar && !parts_built;
            parts.push(if parts_built {
                "no model binder (built from equipment parts)".to_owned()
            } else {
                format!("model error: {e:#}")
            });
        }
    }
    (parts.join(" · "), failed)
}

pub fn inspect(args: Inspect) -> Result<()> {
    let catalog = catalog(&args.game)?;
    if let Some(path) = &args.extract {
        if path.ends_with('/') {
            for p in catalog.source().list(path) {
                println!("{p}");
            }
            return Ok(());
        }
        let bytes = catalog.source().read(path)?;
        let out = args
            .out
            .clone()
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or("extracted").into());
        std::fs::write(&out, &bytes)?;
        println!("wrote {} ({} bytes)", out.display(), bytes.len());
        return Ok(());
    }
    if args.check {
        let list: Vec<_> = catalog
            .enemies
            .iter()
            .filter(|e| args.all || e.boss)
            .cloned()
            .collect();
        // Catalog-level problems (e.g. unreadable PARAMs) would otherwise only
        // show up as bosses with zero hits.
        let mut failures = 0;
        for diagnostic in &catalog.diagnostics {
            let fatal = diagnostic.starts_with("NPC/AI bindings unavailable");
            failures += usize::from(fatal);
            println!(
                "{} catalog: {diagnostic}",
                if fatal { "FAIL" } else { "note" }
            );
        }
        for enemy in &list {
            let (line, failed) = check_enemy(&catalog, enemy);
            failures += failed as usize;
            println!("{}{line}", if failed { "FAIL " } else { "ok   " });
        }
        println!(
            "{}: {} checked, {failures} failed",
            catalog.title.label(),
            list.len()
        );
        anyhow::ensure!(failures == 0, "{failures} enemies failed");
        return Ok(());
    }
    let Some(query) = args.enemy else {
        if args.json {
            println!("{}", serde_json::to_string_pretty(&catalog.enemies)?);
            return Ok(());
        }
        for enemy in catalog.enemies.iter().filter(|e| args.all || e.boss) {
            println!(
                "{}\t{}\t{}",
                enemy.model(),
                enemy.names.join(" / "),
                enemy
                    .battle_ids
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
        return Ok(());
    };
    let enemy = catalog
        .find(&query)
        .with_context(|| format!("no enemy matches {query:?}"))?;
    let data = catalog.load_encounter(enemy.id)?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&data)?);
        return Ok(());
    }
    println!("{} · {}", catalog.title.label(), data.enemy.label());
    #[cfg(feature = "viewer3d")]
    if let Some(id) = args.render {
        let out = args
            .out
            .clone()
            .unwrap_or_else(|| format!("c{:04}-a{id}.png", data.enemy.chr).into());
        render_sheet(&catalog, &data, id, &out)?;
        println!("wrote {}", out.display());
        return Ok(());
    }
    #[cfg(feature = "viewer3d")]
    if let Some(first) = args.gif.first() {
        let out = args
            .out
            .clone()
            .unwrap_or_else(|| format!("c{:04}-a{first}.gif", data.enemy.chr).into());
        render_gif(&catalog, &data, &args.gif, &out)?;
        return Ok(());
    }
    if args.tree {
        for script in &data.scripts {
            let fight = veyveytool_inspector::Fight::new(&script.functions);
            if !fight.has_activate() {
                continue;
            }
            let started = std::time::Instant::now();
            let tree = fight.tree(&veyveytool_inspector::Situation::default());
            println!(
                "\n{} ({:.2}s{})",
                script.file,
                started.elapsed().as_secs_f64(),
                if tree.incomplete { ", incomplete" } else { "" }
            );
            if let Some(act) = tree.opener {
                println!("Opens with Act {act:02}");
            }
            for state in &tree.states {
                if tree.states.len() > 1 {
                    println!("{}", state.label());
                }
                for phase in &state.phases {
                    println!("{}", phase.label());
                    for side in &phase.sides {
                        println!("  {} ({})", side.label(), side.degrees());
                        for range in &side.ranges {
                            let acts: Vec<String> = range
                                .acts
                                .iter()
                                .map(|(a, c)| format!("Act {a:02} {:.0}%", c * 100.0))
                                .collect();
                            println!("    {:<22} {}", range.label(), acts.join(" · "));
                        }
                    }
                }
            }
            for (act, node) in &tree.acts {
                let steps = node
                    .plan
                    .first()
                    .map(|o| {
                        o.steps
                            .iter()
                            .filter(|s| !s.is_bookkeeping())
                            .map(|s| s.describe())
                            .collect::<Vec<_>>()
                            .join(" → ")
                    })
                    .unwrap_or_default();
                let next: Vec<String> = node
                    .next
                    .iter()
                    .take(4)
                    .map(|(a, c)| format!("Act {a:02} {:.0}%", c * 100.0))
                    .collect();
                println!(
                    "  Act {act:02}: {steps}{}",
                    if next.is_empty() {
                        String::new()
                    } else {
                        format!("  then {}", next.join(" · "))
                    }
                );
                if !node.observes.is_empty() {
                    println!("      watches {:?}", node.observes);
                }
            }
            for combo in &tree.combos {
                println!(
                    "  Combo after effect {} ({}):",
                    combo.effect,
                    combo
                        .states
                        .iter()
                        .map(|i| tree.states[*i].label())
                        .collect::<Vec<_>>()
                        .join(" / ")
                );
                for range in &combo.ranges {
                    let list: Vec<String> = range
                        .outcomes
                        .iter()
                        .map(|o| {
                            let anims: Vec<String> = o
                                .steps
                                .iter()
                                .filter_map(|s| match s {
                                    veyveytool_inspector::fight::Step::Observe(e) => {
                                        Some(format!("[watch {e}]"))
                                    }
                                    s => s.animation().map(|a| a.to_string()),
                                })
                                .collect();
                            format!(
                                "{} {:.0}%",
                                if anims.is_empty() {
                                    "nothing".to_owned()
                                } else {
                                    anims.join(" ")
                                },
                                o.chance * 100.0
                            )
                        })
                        .collect();
                    println!("    {:<22} {}", range.label(), list.join(" · "));
                }
            }
            if !tree.assumptions.is_empty() {
                println!("  assumes {:?}", tree.assumptions);
            }
        }
        return Ok(());
    }
    for note in &data.notes {
        println!("  note: {note}");
    }
    for script in &data.scripts {
        println!(
            "\n{} (battle {}, {})",
            script.file, script.battle_id, script.binder
        );
        if let Some(error) = &script.error {
            println!("  error: {error}");
        }
        for act in &script.acts {
            let attacks: Vec<String> = act
                .attacks
                .iter()
                .map(|a| a.animation.to_string())
                .collect();
            println!(
                "  act {:>2}  {:<40} attacks {}",
                act.number,
                script.functions[act.function].name,
                attacks.join(", ")
            );
        }
        if args.source {
            for function in &script.functions {
                println!("\n{}", function.source());
            }
        }
    }
    if let Some(tae) = &data.tae {
        println!(
            "\n{} animations ({:?}) from {}",
            tae.animations.len(),
            tae.flavor,
            data.animations_from.as_deref().unwrap_or("?")
        );
        let attacks = data.attacks();
        for anim in &tae.animations {
            if args.animation.is_some_and(|a| a != anim.id) {
                continue;
            }
            let used = attacks.contains_key(&(anim.id as u32));
            if args.animation.is_none() && !used {
                continue;
            }
            println!(
                "  {} {:.2}s{}",
                anim.name(tae.flavor),
                anim.length(),
                if used { "  (AI attack)" } else { "" }
            );
            if args.animation.is_some() {
                for event in &anim.events {
                    let (label, category) = veyveytool_inspector::describe(event, tae.flavor);
                    println!(
                        "    f{:>4}-{:<4} {:<14} {label}",
                        (event.start * 30.0).round(),
                        if event.end > 1000.0 {
                            "∞".to_owned()
                        } else {
                            format!("{}", (event.end * 30.0).round())
                        },
                        category.label()
                    );
                }
            }
        }
    }
    Ok(())
}

/// An act's attack chain as the app's Copy GIF renders it.
#[cfg(feature = "viewer3d")]
fn render_gif(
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
    for script in &data.scripts {
        let fight = veyveytool_inspector::Fight::new(&script.functions);
        if !fight.has_activate() {
            continue;
        }
        let tree = fight.tree(&veyveytool_inspector::Situation::default());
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
        camera: Camera::fit(model.rig.bounds(&model.default_masks)),
        overlay: Overlay {
            player: Some((3.0, 0.0)),
            rings,
            masks: model.default_masks.clone(),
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
#[cfg(feature = "viewer3d")]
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
#[cfg(feature = "viewer3d")]
fn render_sheet(
    catalog: &Catalog,
    data: &veyveytool_inspector::EnemyData,
    id: u64,
    out: &std::path::Path,
) -> Result<()> {
    use veyveytool_inspector::model::{Camera, Overlay, Renderer};
    let model = catalog.model(data.enemy.chr)?;
    let anim = model
        .animation(id)?
        .with_context(|| format!("no animation {id}"))?;
    let events = data
        .tae
        .as_ref()
        .and_then(|t| t.animations.iter().find(|a| a.id == id))
        .map(|a| a.events.clone())
        .unwrap_or_default();
    let masks = model.default_masks.clone();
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
            &anim,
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

/// The veyveytool data directory (exports go below it) and the notes'
/// managed media folder, where added images are copied.
pub fn notes_path() -> Result<(PathBuf, PathBuf)> {
    let dir = veyveytool_storage::data_dir()?;
    let media = dir.join("notes-media");
    Ok((dir, media))
}

/// Folders note images are looked up in: the managed one, then the config
/// folder's `notes-media` that earlier versions wrote (read only).
pub fn media_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = notes_path()
        .map(|(_, media)| vec![media])
        .unwrap_or_default();
    if let Ok(config) = veyveytool_core::config::dir() {
        dirs.push(config.join("notes-media"));
    }
    dirs
}

/// Where a note's image file is (see [`media_dirs`]).
pub fn resolve_media(path: &str) -> PathBuf {
    let dirs = media_dirs();
    let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
    veyveytool_notes::resolve_in(&refs, path)
}

/// Strategy notes from data.sqlite (call off the UI thread).
pub fn load_notes() -> Result<veyveytool_notes::NoteBook> {
    veyveytool_storage::global()?.notes()
}

/// Publish a complete Lua export without replacing any previous export.
#[cfg(feature = "inspector")]
pub fn save_lua(dir: &std::path::Path, battle: u32, text: &str) -> Result<PathBuf> {
    use std::io::Write as _;
    std::fs::create_dir_all(dir)?;
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    temporary.write_all(text.as_bytes())?;
    temporary.as_file().sync_all()?;
    for number in 1u64.. {
        let name = if number == 1 {
            format!("{battle}-battle.lua")
        } else {
            format!("{battle}-battle ({number}).lua")
        };
        let path = dir.join(name);
        match temporary.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                temporary = error.file;
            }
            Err(error) => {
                return Err(error.error).with_context(|| format!("save {}", path.display()));
            }
        }
    }
    unreachable!("export suffix exhausted")
}

#[cfg(feature = "inspector")]
/// Returns the `(old, new)` ids of new notes stored under another id because
/// another process had taken theirs.
pub fn save_notes(book: &veyveytool_notes::NoteBook) -> Result<Vec<(u64, u64)>> {
    veyveytool_storage::global()?.save_notes(book)
}

pub fn notes(action: NotesAction) -> Result<()> {
    let (_, media) = notes_path()?;
    let mut book = load_notes()?;
    match action {
        NotesAction::Export { game, output } => {
            let game = game.map(|g| {
                Title::from_short(&g)
                    .map(|t| t.short().to_owned())
                    .unwrap_or(g)
            });
            let ids: Vec<u64> = book
                .notes
                .iter()
                .filter(|n| game.as_ref().is_none_or(|g| &n.game == g))
                .map(|n| n.id)
                .collect();
            anyhow::ensure!(!ids.is_empty(), "no notes to export");
            let dirs = media_dirs();
            let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
            let mut bundle = book.export(&ids, &refs)?;
            bundle.labels = veyveytool_storage::global()?.labels()?;
            if let Some(game) = game {
                bundle.labels.entries.retain(|entry| entry.key.game == game);
            }
            std::fs::write(&output, bundle.to_json()?)?;
            println!(
                "exported {} notes ({} images) to {}",
                bundle.notes.len(),
                bundle.files.len(),
                output.display()
            );
        }
        NotesAction::Import { input } => {
            let bundle = veyveytool_notes::Bundle::from_json(&std::fs::read_to_string(&input)?)?;
            let storage = veyveytool_storage::global()?;
            let mut labels = storage.labels()?;
            let (changed, report) = book.import_with_labels(bundle, &media, &mut labels)?;
            save_notes(&book)?;
            storage.save_labels(&labels)?;
            println!(
                "imported {changed} notes and {} names ({} conflicts kept local)",
                report.added,
                report.conflicts.len()
            );
        }
        NotesAction::List { game, enemy } => {
            let short = Title::from_short(&game)
                .map(|t| t.short().to_owned())
                .unwrap_or(game.clone());
            let chr = match enemy {
                Some(q) => Some(
                    catalog(&game)?
                        .find(&q)
                        .with_context(|| format!("no enemy matches {q:?}"))?
                        .chr,
                ),
                None => None,
            };
            for note in book
                .notes
                .iter()
                .filter(|n| n.game == short && chr.is_none_or(|c| n.about_boss(c)))
            {
                println!(
                    "# {} ({})",
                    note.title,
                    note.targets
                        .iter()
                        .map(|t| t.label())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                if !note.body.is_empty() {
                    println!("{}", note.body);
                }
                for media in &note.media {
                    match media {
                        veyveytool_notes::Media::Image { path, caption } => {
                            println!("  image: {path} {caption}")
                        }
                        veyveytool_notes::Media::Video { .. } => {
                            println!("  video: {}", media.video_url(None).unwrap_or_default())
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "inspector"))]
mod lua_export_tests {
    #[test]
    fn complete_exports_never_overwrite_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = super::save_lua(dir.path(), 410000, "return 1").unwrap();
        let second = super::save_lua(dir.path(), 410000, "return 2").unwrap();
        assert_eq!(first.file_name().unwrap(), "410000-battle.lua");
        assert_eq!(second.file_name().unwrap(), "410000-battle (2).lua");
        assert_eq!(std::fs::read_to_string(first).unwrap(), "return 1");
        assert_eq!(std::fs::read_to_string(second).unwrap(), "return 2");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
