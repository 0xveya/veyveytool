//! `veyveytool inspect`: a game's enemies, their AI and animations as text.
use super::catalog;
use anyhow::{Context, Result};
use clap::Args;
use std::path::PathBuf;
use veyveytool_inspector::{
    Catalog, EnemyData, Fight, Script,
    fight::Tree,
    fight::{Outcome, Step},
};

#[derive(Args)]
pub struct Inspect {
    /// Game: dsr, ds2, ds3, sekiro, er (or a game folder).
    pub game: String,
    /// Boss or enemy: model id (`c2240`) or part of a name. Omit to list.
    pub enemy: Option<String>,
    /// List every model, not only bosses.
    #[arg(long)]
    pub all: bool,
    /// Print the Lua of every AI function.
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

pub fn inspect(args: Inspect) -> Result<()> {
    let catalog = catalog(&args.game)?;
    if let Some(path) = &args.extract {
        return extract(&catalog, path, args.out);
    }
    if args.check {
        return check(&catalog, args.all);
    }
    let Some(query) = args.enemy else {
        return list(&catalog, args.all, args.json);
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
            .unwrap_or_else(|| format!("c{:04}-a{id}.png", data.enemy.chr).into());
        super::render::render_sheet(&catalog, &data, id, &out)?;
        println!("wrote {}", out.display());
        return Ok(());
    }
    #[cfg(feature = "viewer3d")]
    if let Some(first) = args.gif.first() {
        let out = args
            .out
            .unwrap_or_else(|| format!("c{:04}-a{first}.gif", data.enemy.chr).into());
        return super::render::render_gif(&catalog, &data, &args.gif, &out);
    }
    if args.tree {
        for (index, script) in data.scripts.iter().enumerate() {
            let fight = Fight::new(&script.functions);
            if script.picks_in_states() || fight.has_activate() {
                let started = std::time::Instant::now();
                let tree = match script.states {
                    Some(_) => data.state_fight(index).unwrap_or_default(),
                    None => veyveytool_inspector::tie_follow_ups(
                        fight.tree(&data.at_the_start()),
                        &data.started_effects(),
                    ),
                };
                print_tree(&script.file, &tree, started.elapsed());
            }
        }
        return Ok(());
    }
    for note in &data.notes {
        println!("  note: {note}");
    }
    for script in &data.scripts {
        print_script(script, args.source);
    }
    print_animations(&data, args.animation);
    Ok(())
}

/// Copy a file out of the game's archives, or list a folder of them.
fn extract(catalog: &Catalog, path: &str, out: Option<PathBuf>) -> Result<()> {
    if path.ends_with('/') {
        for p in catalog.source().list(path) {
            println!("{p}");
        }
        return Ok(());
    }
    let bytes = catalog.source().read(path)?;
    let out = out.unwrap_or_else(|| path.rsplit('/').next().unwrap_or("extracted").into());
    std::fs::write(&out, &bytes)?;
    println!("wrote {} ({} bytes)", out.display(), bytes.len());
    Ok(())
}

/// Run every enemy through [`check_enemy`]; an error if any fails.
fn check(catalog: &Catalog, all: bool) -> Result<()> {
    let list: Vec<_> = catalog
        .enemies
        .iter()
        .filter(|e| all || e.boss)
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
        let (line, failed) = check_enemy(catalog, enemy);
        failures += failed as usize;
        println!("{}{line}", if failed { "FAIL " } else { "ok   " });
    }
    println!(
        "{}: {} checked, {failures} failed",
        catalog.title.label(),
        list.len()
    );
    anyhow::ensure!(failures == 0, "{failures} enemies failed");
    Ok(())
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
        .map(|f| f.odds(&data.at_the_start()).acts.len())
        .unwrap_or(0);
    // A state machine's fight is read as a whole.
    let states = (data.scripts.iter()).position(Script::picks_in_states);
    let odds = match states {
        Some(script) => data.state_fight(script).map_or(0, |tree| tree.acts.len()),
        None => odds,
    };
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
                .find(|a| model.has_animation(data.motion(*a)));
            if let Some(id) = anim {
                match model.animation(data.motion(id)) {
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
            failed |=
                catalog.title != veyveytool_inspector::Title::DarkSouls2Scholar && !parts_built;
            parts.push(if parts_built {
                "no model binder (built from equipment parts)".to_owned()
            } else {
                format!("model error: {e:#}")
            });
        }
    }
    (parts.join(" · "), failed)
}

fn list(catalog: &Catalog, all: bool, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(&catalog.enemies)?);
        return Ok(());
    }
    for enemy in catalog.enemies.iter().filter(|e| all || e.boss) {
        let with = catalog.same_fight(enemy.id);
        let with: Vec<String> = with.into_iter().map(|other| other.name()).collect();
        println!(
            "{}\t{}\t{}{}{}",
            enemy.model(),
            enemy.names.join(" / "),
            enemy
                .battle_ids
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(","),
            if with.is_empty() { "" } else { "\twith " },
            with.join(", ")
        );
    }
    Ok(())
}

fn print_tree(file: &str, tree: &Tree, took: std::time::Duration) {
    println!(
        "\n{} ({:.2}s{})",
        file,
        took.as_secs_f64(),
        if tree.incomplete { ", incomplete" } else { "" }
    );
    for state in &tree.states {
        if tree.states.len() > 1 {
            println!("{}", state.label());
        }
        for phase in &state.phases {
            println!("{}", phase.label());
            for first in &phase.first {
                println!("  {}: {}", first.label(), first.describe());
            }
            for side in &phase.sides {
                println!("  {} ({})", side.label(), side.degrees());
                for range in &side.ranges {
                    let mut odds = act_odds(&range.acts);
                    if let Some(idle) = range.idle.filter(|_| range.none > 0.01) {
                        odds += if odds.is_empty() { "" } else { " · " };
                        odds += &format!("{} {:.0}%", idle.label(), range.none * 100.);
                    }
                    println!("    {:<22} {odds}", range.label());
                }
            }
        }
    }
    for (act, node) in &tree.acts {
        let next = &node.next[..node.next.len().min(4)];
        println!(
            "  Act {act:02}: {}{}",
            plan_text(&node.plan),
            if next.is_empty() {
                String::new()
            } else {
                format!("  then {}", act_odds(next))
            }
        );
        if !node.observes.is_empty() {
            println!("      followed up on {:?}", node.observes);
        }
    }
    for combo in &tree.combos {
        println!(
            "  Combo after effect {} ({}):",
            combo.effect,
            tree.places_label(&combo.places)
                .unwrap_or_else(|| "always".into())
        );
        for side in &combo.sides {
            println!("    {} ({})", side.label(), side.degrees());
            for range in &side.ranges {
                let outcomes: Vec<String> = range.outcomes.iter().map(outcome_text).collect();
                println!("      {:<22} {}", range.label(), outcomes.join(" · "));
            }
        }
    }
    if !tree.assumptions.is_empty() {
        println!("  assumes {:?}", tree.assumptions);
    }
}

fn print_script(script: &Script, source: bool) {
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
    if source {
        println!("\n{}", script.text(None).text);
    }
}

/// The animations the AI attacks with, or one of any use with its events.
fn print_animations(data: &EnemyData, animation: Option<u64>) {
    let Some(tae) = &data.tae else {
        return;
    };
    println!(
        "\n{} animations ({:?}) from {}",
        tae.animations.len(),
        tae.flavor,
        data.animations_from.as_deref().unwrap_or("?")
    );
    let attacks = data.attacks();
    for anim in &tae.animations {
        if animation.is_some_and(|a| a != anim.id) {
            continue;
        }
        let used = attacks.contains_key(&(anim.id as u32));
        if animation.is_none() && !used {
            continue;
        }
        println!(
            "  {} {:.2}s{}",
            anim.name(tae.flavor),
            anim.length(),
            if used { "  (AI attack)" } else { "" }
        );
        if animation.is_some() {
            for event in &anim.events {
                let (label, category) = veyveytool_inspector::describe(event, tae.flavor);
                println!(
                    "    f{:>4}-{:<4} {:<14} {label}",
                    (event.start * 30.0).round(),
                    end_frame(event.end),
                    category.label()
                );
            }
        }
    }
}

fn act_odds(acts: &[(u32, f64)]) -> String {
    let acts: Vec<String> = acts
        .iter()
        .map(|(act, chance)| format!("Act {act:02} {:.0}%", chance * 100.0))
        .collect();
    acts.join(" · ")
}

/// What an act does in its likeliest plan, the first.
fn plan_text(plan: &[Outcome]) -> String {
    let Some(outcome) = plan.first() else {
        return String::new();
    };
    let steps: Vec<_> = (outcome.steps.iter())
        .filter(|step| !step.is_bookkeeping())
        .map(Step::describe)
        .collect();
    steps.join(" → ")
}

/// A combo's animations and the effects it watches for, with its odds.
fn outcome_text(outcome: &Outcome) -> String {
    let steps: Vec<String> = (outcome.steps.iter())
        .filter_map(|step| match step {
            Step::Observe(effect) => Some(format!("[watch {effect}]")),
            step => step.animation().map(|animation| animation.to_string()),
        })
        .collect();
    format!(
        "{} {:.0}%",
        if steps.is_empty() {
            "nothing".to_owned()
        } else {
            steps.join(" ")
        },
        outcome.chance * 100.0
    )
}

/// The frame an event ends at; some last for as long as the animation is held.
fn end_frame(seconds: f32) -> String {
    if seconds > 1000.0 {
        "∞".to_owned()
    } else {
        format!("{}", (seconds * 30.0).round())
    }
}

#[cfg(test)]
mod tests {
    use super::{Outcome, Step, act_odds, end_frame, outcome_text, plan_text};

    fn outcome(chance: f64, steps: Vec<Step>) -> Outcome {
        Outcome { chance, steps }
    }

    fn attack(animation: u32) -> Step {
        Step::Attack {
            anim: animation,
            goal: String::new(),
        }
    }

    #[test]
    fn acts_are_listed_with_their_odds() {
        assert_eq!(act_odds(&[]), "");
        assert_eq!(
            act_odds(&[(3, 0.254), (12, 0.746)]),
            "Act 03 25% · Act 12 75%"
        );
    }

    #[test]
    fn plans_leave_out_bookkeeping() {
        assert_eq!(plan_text(&[]), "");
        let flag = Step::SetFlag {
            index: 1,
            value: 2.0,
        };
        assert!(flag.is_bookkeeping());
        let (first, second) = (attack(3000), attack(3001));
        let expected = format!("{} → {}", first.describe(), second.describe());
        let plan = [
            outcome(0.6, vec![first, flag, second]),
            outcome(0.4, vec![attack(3002)]),
        ];
        assert_eq!(plan_text(&plan), expected);
    }

    #[test]
    fn combos_name_what_they_play_and_watch() {
        assert_eq!(outcome_text(&outcome(0.2, Vec::new())), "nothing 20%");
        let steps = vec![Step::Observe(5), Step::Call("Wait".into()), attack(3000)];
        assert_eq!(outcome_text(&outcome(1.0, steps)), "[watch 5] 3000 100%");
    }

    #[test]
    fn endless_events_have_no_last_frame() {
        assert_eq!(end_frame(1.51), "45");
        assert_eq!(end_frame(9999.0), "∞");
    }
}
