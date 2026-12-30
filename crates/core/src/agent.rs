//! Machine-friendly game control for agents, scripts and CUA drivers.
//!
//! Every step prints exactly one JSON object, so an agent can parse results
//! without scraping text, and never prompts. Steps run through a running
//! veyveytool window attached to the game when there is one; otherwise this
//! process starts its own headless game worker once and reuses it for the
//! rest of a batch (it is itself reachable by other agent calls meanwhile).
//! Nothing here sends keyboard or mouse input: drive the game window with a
//! computer-use tool, and use `focus` first so that input lands in the game.
use crate::{
    connection, ipc,
    maps::{self, GameEdition},
    route::{game_id, parse_game},
    service::{self, Request},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use veyveytool_games::Game;

/// One agent step, as typed on the command line or as a batch line.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Running games and veyveytool windows.
    Status,
    /// Attachment, loading state and current values of a game.
    State {
        game: Game,
    },
    /// Count hits, which `state` then shows, until it's turned off.
    Hits {
        game: Game,
        on: bool,
    },
    /// Run a practice command (see `command list`).
    Run {
        game: Game,
        name: String,
        value: Option<String>,
    },
    /// Warp to a destination ID, map place ID or name.
    Warp {
        game: Game,
        target: String,
    },
    /// Read or set a DS1 event flag (e.g. clear a boss kill to respawn it).
    Flag {
        game: Game,
        id: u32,
        value: Option<bool>,
    },
    /// Spawn an item by its name in the catalog, or by its id in DS1.
    Item {
        game: Game,
        item: String,
        quantity: u32,
    },
    /// What a save made now is about: boss, weapon, level and dead bosses.
    Facts {
        game: Game,
    },
    /// The phases of the targeted boss, and which one it is in.
    Phases {
        game: Game,
    },
    /// Automatic progress: boss kills, lit bonfires, unlocked graces.
    Progress {
        game: Game,
    },
    /// Time the per-tick game reads (values, loaded state, target).
    Bench {
        game: Game,
        ticks: usize,
    },
    /// Every hit the game works out during some seconds (Elden Ring).
    Damage {
        game: Game,
        time: Duration,
    },
    /// Switch recording boss fights on or off, or show how it goes.
    Record {
        game: Game,
        action: Option<String>,
    },
    /// The bosses with recorded fights, or the attempts at one of them.
    Fights {
        game: Game,
        boss: Option<String>,
    },
    /// Everything noted in one recorded attempt.
    Fight {
        id: i64,
    },
    /// Where the calculated distances of a boss's swings disagree with the hits that
    /// were recorded.
    Gaps {
        game: Game,
        boss: String,
    },
    /// How far the calculated ways of a boss and the player are from the recorded ones.
    Paths {
        game: Game,
        boss: String,
    },
    /// Map places, optionally filtered.
    Places {
        game: Game,
        kind: Option<String>,
        query: Option<String>,
        limit: usize,
    },
    /// Wait until the game is attached, or attached and loaded in.
    Wait {
        game: Game,
        loaded: bool,
        timeout: Duration,
    },
    /// Bring the game window to the front so computer-use input reaches it.
    Focus {
        game: Game,
    },
    /// Hold keys on a virtual keyboard the game accepts (focuses it first).
    Key {
        game: Game,
        presses: Vec<crate::input::Press>,
    },
    /// Press buttons on a virtual gamepad the game reads directly.
    Pad {
        presses: Vec<crate::input::PadPress>,
    },
    /// Drive the camera tool (`on`, `move`, `node`, `play`, ...).
    Camera {
        game: Game,
        action: String,
    },
    /// Draw inside the game through the overlay DLL (`test`, `status`, ...).
    Overlay {
        game: Game,
        action: String,
    },
    Sleep(Duration),
}

pub const HELP: &str = "\
Batch steps, one per line (# starts a comment):
  status
  state <game>
  run <game> <command> [value]      e.g. run ds1 no-death on
                                    run ds1 startup-spawn off  (new-game item spawn)
                                    run ds1 saves next  (load|next|previous|random|import|read-only)
  warp <game> <target>              destination id, place id or name
  flag <game> <id> [on|off]         read or set an event flag (ds1),
                                    e.g. flag ds1 3 off  (respawn Bell Gargoyles)
  item <game> <name> [count]        spawn an item, e.g. item ds1 \"Homeward Bone\" 5
  phases <game>                     the phases of the boss you target: which one it is
                                    in, and which it can be put into with e.g.
                                    run ds3 target-phase Gwyn  (or target-next-phase)
  progress <game>
  facts <game>
  hits <game> on|off
  bench <game> [ticks]              time control and target reads (default 200 ticks)
  damage <game> [seconds]           every hit the game works out meanwhile (er 2.7.2),
                                    10 seconds unless given
  record <game> [on|off|attempt|practice|retry]
                                    record boss fights (er 2.7.2) while a window or
                                    `agent serve` stays attached, as attempts or practice
  fights <game> [boss]              bosses with recorded fights, or the attempts at one
  fight <number>                    everything noted in one attempt
  gaps <game> <boss>                where calculated distances and recorded hits disagree
  paths <game> <boss>               how far the calculated ways of both are from the
                                    recorded ones, for every attack
  places <game> [--kind K] [--query Q] [--limit N]
  wait <game> attached|loaded [seconds]
  focus <game>
  key <game> <key> [seconds] ...    e.g. key ds1 w 2 shift+w 1 e
  pad <button> [seconds] ...        virtual gamepad (Linux), e.g. pad rs ls-up 2 a
                                    (a b x y lb rb lt rt back start ls rs up down
                                    left right ls-up/down/left/right rs-…)
  overlay bundled                   check the DLL in this build, without a game
  overlay <game> check              load the in-game overlay and say what is wrong with it
  overlay <game> test [seconds] [camera ADDRESS [FOV]]
                                    load the in-game overlay and draw a test pattern
                                    (also: status, clear, input, block keyboard|mouse|all|off, eject)
  camera <ds1|ds2|ds3|er> [action ...]
                                    drive the camera tool and print its state:
                                    on, off, fov DEG, hud, stealth, hide-model, speed X|off,
                                    pause, step, time H|off (Dark Souls: simulated
                                    lighting); er only: sun H|off, clock HH:MM;
                                    move RIGHT UP FWD, player-here, player-back, noclip [on|off]
                                    (not ds2), turn YAW [PITCH], new-path, node, replace-node,
                                    delete-node, select-node N, play, pause-path, stop,
                                    seek S, duration S, loop, mode world|player,
                                    save NAME, recall NAME, delete-spot NAME,
                                    export PATH_FILE, import PATH_FILE,
                                    retime-node N S, value N fov|time|speed V|none,
                                    curve N motion|fov|time|speed
                                      auto|linear|smooth|ease-in|ease-out|hold
  sleep <milliseconds>
Games: ds1, ds2, ds3, bb, er. Quote arguments with spaces: warp ds1 \"Asylum Demon\"";

/// Split a line like a shell would: whitespace separated, with quotes.
fn words(line: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => current.push(c),
            // A quote opens a quoted word only at the start of a word, so
            // apostrophes inside names ("Sen's Fortress") stay literal.
            (None, '"' | '\'') if current.is_empty() && !started => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started || !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            (None, c) => current.push(c),
        }
    }
    ensure!(quote.is_none(), "Unclosed quote");
    if started || !current.is_empty() {
        words.push(current);
    }
    Ok(words)
}

/// Parse one batch line; blank lines and comments give `None`.
pub fn parse(line: &str) -> Result<Option<Step>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    parse_words(&words(line)?).map(Some)
}

/// Parse a step that is split into words already, like the arguments of a
/// command line.
pub fn parse_words(words: &[String]) -> Result<Step> {
    ensure!(!words.is_empty(), "Empty step");
    let arg = |i: usize, what: &str| -> Result<&str> {
        words
            .get(i)
            .map(String::as_str)
            .with_context(|| format!("{} needs {what}", words[0]))
    };
    let game = || parse_game(arg(1, "a game")?);
    Ok(match words[0].as_str() {
        "status" => Step::Status,
        "state" => Step::State { game: game()? },
        "run" => Step::Run {
            game: game()?,
            name: arg(2, "a command name")?.into(),
            value: words.get(3).cloned(),
        },
        "warp" => Step::Warp {
            game: game()?,
            target: words[2..].join(" "),
        },
        "flag" => Step::Flag {
            game: game()?,
            id: arg(2, "a flag id")?.parse()?,
            value: match words.get(3).map(String::as_str) {
                None => None,
                Some("on" | "1" | "true") => Some(true),
                Some("off" | "0" | "false") => Some(false),
                Some(other) => bail!("flag value {other}: use on or off"),
            },
        },
        "item" => {
            let game = game()?;
            let mut rest: Vec<String> = words[2..].to_vec();
            let quantity = match rest.last().map(|w| w.parse::<u32>()) {
                Some(Ok(n)) if rest.len() > 1 => {
                    rest.pop();
                    n
                }
                _ => 1,
            };
            ensure!(!rest.is_empty(), "item needs an item name or id");
            Step::Item {
                game,
                item: rest.join(" "),
                quantity,
            }
        }
        "progress" => Step::Progress { game: game()? },
        "phases" => Step::Phases { game: game()? },
        "facts" => Step::Facts { game: game()? },
        "hits" => Step::Hits {
            game: game()?,
            on: match arg(2, "on or off")? {
                "on" => true,
                "off" => false,
                other => bail!("hits {other}: use on or off"),
            },
        },
        "bench" => Step::Bench {
            game: game()?,
            ticks: words.get(2).map_or(Ok(200), |n| n.parse())?,
        },
        "damage" => Step::Damage {
            game: game()?,
            time: {
                let seconds = words.get(2).map_or(Ok(10.), |s| s.parse::<f64>())?;
                ensure!(seconds.is_finite(), "damage needs a number of seconds");
                Duration::from_secs_f64(seconds.clamp(0., 300.))
            },
        },
        "record" => {
            let action = words.get(2).cloned();
            crate::fights::hotkey::parse(action.as_deref(), &Default::default())?;
            Step::Record {
                game: game()?,
                action,
            }
        }
        "fights" => Step::Fights {
            game: game()?,
            boss: (words.len() > 2).then(|| words[2..].join(" ")),
        },
        "fight" => Step::Fight {
            id: arg(1, "the number of an attempt")?.parse()?,
        },
        "gaps" | "paths" => {
            let game = game()?;
            arg(2, "a boss")?;
            let boss = words[2..].join(" ");
            match words[0].as_str() {
                "gaps" => Step::Gaps { game, boss },
                _ => Step::Paths { game, boss },
            }
        }
        "places" => {
            let game = game()?;
            let mut kind = None;
            let mut query = None;
            let mut limit = 50;
            let mut rest = words.iter().skip(2);
            while let Some(flag) = rest.next() {
                let value = rest
                    .next()
                    .with_context(|| format!("{flag} needs a value"))?;
                match flag.as_str() {
                    "--kind" => kind = Some(value.clone()),
                    "--query" => query = Some(value.clone()),
                    "--limit" => limit = value.parse()?,
                    other => bail!("Unknown places option {other}"),
                }
            }
            Step::Places {
                game,
                kind,
                query,
                limit,
            }
        }
        "wait" => Step::Wait {
            game: game()?,
            loaded: match arg(2, "attached or loaded")? {
                "loaded" => true,
                "attached" => false,
                other => bail!("wait {other}: use attached or loaded"),
            },
            timeout: {
                let seconds = words.get(3).map_or(Ok(60.), |s| s.parse::<f64>())?;
                ensure!(seconds.is_finite(), "wait needs a number of seconds");
                Duration::from_secs_f64(seconds.clamp(0., 600.))
            },
        },
        "focus" => Step::Focus { game: game()? },
        "key" => Step::Key {
            game: game()?,
            presses: crate::input::parse(&words[2..])?,
        },
        "pad" => Step::Pad {
            presses: crate::input::parse_pad(&words[1..])?,
        },
        "camera" => Step::Camera {
            game: game()?,
            action: words[2..].join(" "),
        },
        "overlay" => Step::Overlay {
            game: game()?,
            action: {
                let action = words.get(2).map_or("status", String::as_str);
                ensure!(
                    [
                        "check", "test", "status", "clear", "input", "block", "eject"
                    ]
                    .contains(&action),
                    "overlay {action}: use check, test, status, clear, input, block or eject"
                );
                words[2..].join(" ")
            },
        },
        "sleep" => Step::Sleep(Duration::from_millis(
            arg(1, "milliseconds")?.parse::<u64>()?.min(600_000),
        )),
        other => bail!("Unknown step {other:?}\n{HELP}"),
    })
}

/// A headless game worker owned by this process.
struct Local {
    game: Game,
    client: service::Client,
    updates: tokio::sync::watch::Receiver<service::Snapshot>,
}

impl Local {
    fn start(game: Game) -> Result<Self> {
        let (client, updates) = service::start(game)?;
        let mut local = Self {
            game,
            client,
            updates,
        };
        local.request(Request::Scan)?;
        let processes = local.updates.borrow().processes.clone();
        let mut matching = processes.iter().filter(|p| p.game == game);
        let process = matching
            .next()
            .with_context(|| format!("{game} is not running"))?;
        ensure!(
            matching.next().is_none(),
            "Several {game} processes are running"
        );
        // Under Proton the game only runs injected bootstrap code while its
        // window is in front.
        let _ = focus(game);
        local.request(Request::Attach(process.pid))?;
        ensure!(
            local.updates.borrow().connection.is_some(),
            "Could not attach: {}",
            local.updates.borrow().status
        );
        Ok(local)
    }

    /// Send a request and wait until the worker has applied it.
    fn request(&mut self, request: Request) -> Result<()> {
        let revision = self.updates.borrow().revision;
        self.client.send(request)?;
        let deadline = Instant::now() + Duration::from_secs(40);
        while self.updates.borrow().revision <= revision {
            ensure!(Instant::now() < deadline, "The game worker did not respond");
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    fn command(&self, name: &str, value: Option<String>) -> Result<String> {
        let (reply, receiver) = std::sync::mpsc::sync_channel(1);
        self.client.send(Request::External {
            command: ipc::Command {
                game: game_id(self.game).into(),
                pid: None,
                name: name.into(),
                value,
            },
            reply,
            cancelled: Default::default(),
            deadline: Instant::now() + Duration::from_secs(5),
        })?;
        receiver
            .recv_timeout(Duration::from_secs(45))
            .context("The game worker did not respond")?
            .map_err(anyhow::Error::msg)
    }
}

/// Runs steps, reusing one local worker per batch when no window is open.
#[derive(Default)]
pub struct Session {
    local: Option<Local>,
    paths: Option<Paths>,
}

/// Compares the calculated ways in the fights against a boss with the recorded ones.
pub type Paths = fn(Game, &str) -> Result<Value>;

impl Session {
    /// Answers `paths` with this. It needs the game's files, which this crate doesn't read.
    pub fn with_paths(self, paths: Paths) -> Self {
        Self {
            paths: Some(paths),
            ..self
        }
    }

    fn command(&mut self, game: Game, name: &str, value: Option<String>) -> Result<String> {
        if let Some(local) = &self.local {
            ensure!(
                local.game == game,
                "This batch is attached to {}; run other games in a separate batch",
                local.game
            );
            return local.command(name, value);
        }
        let forwarded = ipc::forward_output(ipc::Command {
            game: game_id(game).into(),
            pid: None,
            name: name.into(),
            value: value.clone(),
        });
        match forwarded {
            Ok(Some(output)) => Ok(output),
            Ok(None) => {
                self.local = Some(Local::start(game)?);
                self.command(game, name, value)
            }
            Err(error) => Err(error),
        }
    }

    fn state(&mut self, game: Game) -> Result<Value> {
        Ok(serde_json::from_str(&self.command(game, "@state", None)?)?)
    }

    /// Run one step and return its JSON result.
    pub fn execute(&mut self, step: &Step) -> Result<Value> {
        Ok(match step {
            Step::Status => {
                let processes: Vec<Value> = connection::scan()
                    .iter()
                    .map(|p| json!({ "game": game_id(p.game), "pid": p.pid, "label": p.label }))
                    .collect();
                let windows: Vec<Value> = ipc::residents()?
                    .into_iter()
                    .map(|(game, pid)| json!({ "game": game, "attached_pid": pid }))
                    .collect();
                json!({ "processes": processes, "veyveytool": windows })
            }
            Step::State { game } => self.state(*game)?,
            // A settings change: no game or window needed.
            Step::Run { game, name, value } if name == crate::startup_spawn::COMMAND => {
                let change = crate::startup_spawn::Change::parse(value.as_deref())?;
                let entry = crate::startup_spawn::update(*game, change)?.get(*game);
                json!({ "ran": name, "value": value, "enabled": entry.enabled, "item": entry.item })
            }
            Step::Run { game, name, value } if name == crate::saves::COMMAND => {
                let done = crate::saves::run(Some(*game), value.as_deref())?;
                json!({ "ran": name, "value": value, "done": done })
            }
            Step::Run { game, name, value } if name == crate::hits::COMMAND => {
                let command = crate::ipc::Command {
                    game: crate::route::game_id(*game).into(),
                    pid: None,
                    name: name.clone(),
                    value: value.clone(),
                };
                let done = crate::ipc::forward_own(command)?
                    .context("Open veyveytool to count hits")?
                    .map_err(anyhow::Error::msg)?;
                json!({ "ran": name, "value": value, "done": done })
            }
            Step::Run { game, name, value } => {
                self.command(*game, name, value.clone())?;
                json!({ "ran": name, "value": value })
            }
            Step::Warp { game, target } => {
                // DS2 runs warp code only while its window is in front.
                let _ = focus(*game);
                // Resolve offline first: a typo never attaches to the game.
                let resolved = match maps::warp::find((*game).into(), target)? {
                    maps::warp::WarpTarget::Catalog { destination_id } => destination_id,
                    maps::warp::WarpTarget::Point { anchor_id, .. } => anchor_id,
                };
                let mut result: Value =
                    serde_json::from_str(&self.command(*game, "@warp", Some(resolved))?)?;
                // Return once the player stands at the destination, so the
                // next step (or a computer-use click) sees the new area.
                let loaded =
                    |state: &Value| state["player_loaded"] == true && state["ready"] == true;
                let started = Instant::now();
                let mut left = false;
                while started.elapsed() < Duration::from_millis(2500) {
                    if self.state(*game).is_ok_and(|s| !loaded(&s)) {
                        left = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                let deadline = Instant::now() + Duration::from_secs(90);
                while left && Instant::now() < deadline {
                    if self.state(*game).is_ok_and(|s| loaded(&s)) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                // Short warps keep the player loaded, so only a load that was
                // seen to start can be reported as done.
                result["loaded"] = json!(left.then(|| self.state(*game).is_ok_and(|s| loaded(&s))));
                result
            }
            Step::Flag { game, id, value } => {
                let arg = match value {
                    Some(v) => format!("{id} {}", if *v { "on" } else { "off" }),
                    None => id.to_string(),
                };
                serde_json::from_str(&self.command(*game, "@flag", Some(arg))?)?
            }
            Step::Item {
                game,
                item,
                quantity,
            } => serde_json::from_str(&self.command(
                *game,
                "@item",
                Some(format!("{quantity} {item}")),
            )?)?,
            Step::Hits { game, on } => {
                let on = if *on { "on" } else { "off" };
                serde_json::from_str(&self.command(*game, "@hits", Some(on.into()))?)?
            }
            Step::Phases { game } => serde_json::from_str(&self.command(*game, "@phases", None)?)?,
            Step::Facts { game } => serde_json::from_str(&self.command(*game, "@facts", None)?)?,
            Step::Progress { game } => {
                serde_json::from_str(&self.command(*game, "@progress", None)?)?
            }
            Step::Bench { game, ticks } => {
                serde_json::from_str(&self.command(*game, "@bench", Some(ticks.to_string()))?)?
            }
            Step::Damage { game, time } => {
                let start = format!("start {}", time.as_secs_f32());
                self.command(*game, "@damage", Some(start))?;
                std::thread::sleep(*time);
                serde_json::from_str(&self.command(*game, "@damage", Some("stop".into()))?)?
            }
            Step::Record { game, action } => {
                serde_json::from_str(&self.command(*game, "@record", action.clone())?)?
            }
            Step::Fights { game, boss } => crate::fights::report::list(*game, boss.as_deref())?,
            Step::Fight { id } => crate::fights::report::timeline(*id)?,
            Step::Gaps { game, boss } => crate::fights::report::gaps(*game, boss)?,
            Step::Paths { game, boss } => {
                let paths = self.paths.context("This build can't calculate ways")?;
                paths(*game, boss)?
            }
            Step::Places {
                game,
                kind,
                query,
                limit,
            } => places(*game, kind.as_deref(), query.as_deref(), *limit)?,
            Step::Wait {
                game,
                loaded,
                timeout,
            } => {
                let deadline = Instant::now() + *timeout;
                loop {
                    let state = self.state(*game);
                    if let Ok(state) = &state
                        && (!loaded || (state["player_loaded"] == true && state["ready"] == true))
                    {
                        break json!({ "waited": if *loaded { "loaded" } else { "attached" } });
                    }
                    if Instant::now() >= deadline {
                        bail!(
                            "Timed out waiting for {game} to be {}: {}",
                            if *loaded { "loaded" } else { "attached" },
                            state.map_or_else(|e| format!("{e:#}"), |s| s.to_string())
                        );
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
            Step::Focus { game } => focus(*game)?,
            Step::Key { game, presses } => {
                let _ = focus(*game);
                crate::input::send(presses)?;
                json!({ "pressed": presses.len() })
            }
            Step::Pad { presses } => {
                crate::input::send_pad(presses)?;
                json!({ "pressed": presses.len() })
            }
            Step::Camera { game, action } => {
                // Proton runs injected code while the game window is in front.
                let _ = focus(*game);
                serde_json::from_str(&self.command(*game, "@camera", Some(action.clone()))?)?
            }
            Step::Overlay { game, action } => {
                let action = if action.is_empty() { "status" } else { action };
                // Proton runs injected code while the game window is in front.
                let _ = focus(*game);
                serde_json::from_str(&self.command(*game, "@overlay", Some(action.to_owned()))?)?
            }
            Step::Sleep(duration) => {
                std::thread::sleep(*duration);
                json!({ "slept_ms": duration.as_millis() as u64 })
            }
        })
    }
}

fn places(game: Game, kind: Option<&str>, query: Option<&str>, limit: usize) -> Result<Value> {
    let edition: GameEdition = game.into();
    let pack = maps::library::pack(edition)?;
    let mut matches = query.map(crate::search::label_filter);
    let found: Vec<Value> = pack
        .places
        .iter()
        .filter(|p| kind.is_none_or(|k| p.kind.eq_ignore_ascii_case(k)))
        .filter(|p| matches.as_mut().is_none_or(|matches| matches(&p.name)))
        .take(limit.min(1000))
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "kind": p.kind,
                "area": p.area_id,
                "warp": p.destination_id,
            })
        })
        .collect();
    Ok(json!({ "pack": pack.id, "places": found }))
}

/// Focus the game's window (niri and Hyprland). Some games (DS2) only run
/// injected code such as warps while their window is in front.
pub fn focus_game(game: Game) -> Result<Value> {
    focus(game)
}

/// Focus this process's own window again (niri), after `focus_game`.
pub fn focus_self() -> Result<()> {
    if std::env::var_os("SWAYSOCK").is_some() && std::env::var_os("NIRI_SOCKET").is_none() {
        let status = std::process::Command::new("swaymsg")
            .arg(format!("[pid={}] focus", std::process::id()))
            .stdout(std::process::Stdio::null())
            .status()?;
        ensure!(status.success(), "sway could not focus this window");
        return Ok(());
    }
    ensure!(
        std::env::var_os("NIRI_SOCKET").is_some(),
        "Only supported on niri and sway"
    );
    let output = std::process::Command::new("niri")
        .args(["msg", "--json", "windows"])
        .output()?;
    let windows: Vec<Value> = serde_json::from_slice(&output.stdout)?;
    let id = windows
        .iter()
        .find(|w| w["pid"].as_u64() == Some(u64::from(std::process::id())))
        .and_then(|w| w["id"].as_u64())
        .context("No window for this process")?;
    std::process::Command::new("niri")
        .args(["msg", "action", "focus-window", "--id", &id.to_string()])
        .stdout(std::process::Stdio::null())
        .status()?;
    Ok(())
}

/// Focus the game's window: niri and Hyprland on Linux.
fn focus(game: Game) -> Result<Value> {
    // The process veyveytool is attached to, when that is this game: with
    // two copies running, the first one found may not be the right one.
    let attached = (veyveytool_games::attached::game().ok() == Some(game))
        .then(|| veyveytool_games::attached::pid().ok())
        .flatten()
        .map(|pid| pid.as_u32());
    let pid = attached
        .or_else(|| {
            connection::scan()
                .into_iter()
                .find(|p| p.game == game)
                .map(|p| p.pid)
        })
        .with_context(|| format!("{game} is not running"))?;
    let title_hint = match game {
        Game::DarkSouls1 => "dark souls",
        Game::DarkSouls2 => "dark souls ii",
        Game::DarkSouls3 => "dark souls iii",
        Game::Bloodborne => "bloodborne",
        Game::EldenRing => "elden ring",
    };
    if std::env::var_os("NIRI_SOCKET").is_some() {
        let output = std::process::Command::new("niri")
            .args(["msg", "--json", "windows"])
            .output()
            .context("Run niri msg")?;
        let windows: Vec<Value> = serde_json::from_slice(&output.stdout)?;
        // Never pick veyveytool's own windows, whose titles name the game too.
        let candidates: Vec<&Value> = windows
            .iter()
            .filter(|w| w["app_id"].as_str() != Some("veyveytool"))
            .collect();
        let titled = |w: &&&Value| {
            w["title"]
                .as_str()
                .is_some_and(|t| t.to_lowercase().starts_with(title_hint))
        };
        let window = candidates
            .iter()
            .find(|w| w["pid"].as_u64() == Some(u64::from(pid)))
            .or_else(|| {
                candidates.iter().find(|w| {
                    titled(w)
                        && w["app_id"]
                            .as_str()
                            .is_some_and(|a| a.starts_with("steam_app_"))
                })
            })
            .or_else(|| candidates.iter().find(titled))
            .copied()
            .context("No window found for the game")?;
        let id = window["id"].as_u64().context("Window without id")?;
        let status = std::process::Command::new("niri")
            .args(["msg", "action", "focus-window", "--id", &id.to_string()])
            .stdout(std::process::Stdio::null())
            .status()?;
        ensure!(status.success(), "niri could not focus the window");
        return Ok(json!({ "focused": id, "pid": pid, "title": window["title"] }));
    }
    if std::env::var_os("SWAYSOCK").is_some() {
        // Xwayland games have no pid in sway's tree: match Steam's window
        // class and the title instead.
        let criteria = format!("[class=\"^steam_app_\" title=\"(?i)^{title_hint}\"] focus");
        let status = std::process::Command::new("swaymsg")
            .arg(&criteria)
            .stdout(std::process::Stdio::null())
            .status()?;
        ensure!(status.success(), "sway could not focus the game window");
        return Ok(json!({ "focused": pid }));
    }
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        let status = std::process::Command::new("hyprctl")
            .args(["dispatch", "focuswindow", &format!("pid:{pid}")])
            .stdout(std::process::Stdio::null())
            .status()?;
        ensure!(status.success(), "Hyprland could not focus the window");
        return Ok(json!({ "focused": pid }));
    }
    bail!("Focusing windows is supported on niri, sway and Hyprland; click the game window instead")
}

/// Run `text` as a batch, printing one JSON line per step. Returns whether
/// every step succeeded. Stops at the first failure unless `keep_going`.
pub fn batch(
    mut session: Session,
    text: &str,
    keep_going: bool,
    mut out: impl std::io::Write,
) -> Result<bool> {
    let mut ok = true;
    for (index, line) in text.lines().enumerate() {
        let result = parse(line).and_then(|step| match step {
            Some(step) => session.execute(&step).map(Some),
            None => Ok(None),
        });
        let record = match result {
            Ok(None) => continue,
            Ok(Some(value)) => {
                json!({ "line": index + 1, "step": line.trim(), "ok": true, "result": value })
            }
            Err(error) => {
                ok = false;
                json!({ "line": index + 1, "step": line.trim(), "ok": false, "error": format!("{error:#}") })
            }
        };
        writeln!(out, "{record}")?;
        out.flush()?;
        if !ok && !keep_going {
            break;
        }
    }
    Ok(ok)
}

/// Keep a headless worker attached to `game` until interrupted, so agent
/// calls from other processes are fast and share one attachment.
pub fn serve(game: Game) -> Result<()> {
    let local = Local::start(game)?;
    println!(
        "{}",
        json!({ "serving": game_id(game), "pid": local.updates.borrow().pid })
    );
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if local.updates.borrow().connection.is_none() {
            bail!("Detached from {game}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_keep_their_quotes_and_spaces() {
        let step = ["warp", "ds1", "The \"Old\" Hero # 2"].map(String::from);
        assert_eq!(
            parse_words(&step).unwrap(),
            Step::Warp {
                game: Game::DarkSouls1,
                target: "The \"Old\" Hero # 2".into()
            }
        );
        assert!(parse_words(&[]).is_err());
    }

    #[test]
    fn batch_lines_parse_with_quotes_and_comments() {
        assert_eq!(parse("  # note").unwrap(), None);
        assert_eq!(
            parse("warp ds1 \"Asylum Demon\"").unwrap(),
            Some(Step::Warp {
                game: Game::DarkSouls1,
                target: "Asylum Demon".into()
            })
        );
        assert_eq!(
            parse("run ds2 no-death on").unwrap(),
            Some(Step::Run {
                game: Game::DarkSouls2,
                name: "no-death".into(),
                value: Some("on".into())
            })
        );
        assert!(matches!(
            parse("wait er loaded 5").unwrap(),
            Some(Step::Wait { loaded: true, .. })
        ));
        assert!(parse("warp xx a").is_err());
        assert!(parse("places").is_err());
        assert!(parse("wait ds1 loaded nan").is_err());
        assert_eq!(
            parse("warp ds1 Sen's Fortress").unwrap(),
            Some(Step::Warp {
                game: Game::DarkSouls1,
                target: "Sen's Fortress".into()
            })
        );
        assert!(parse("run ds1 'oops").is_err());
        let places = places(Game::DarkSouls1, Some("boss"), Some("asylum"), 5).unwrap();
        assert_eq!(places["places"][0]["name"], "Asylum Demon");
    }

    #[test]
    fn fight_steps_parse() {
        assert_eq!(
            parse("fights er Morgott, the Omen King").unwrap(),
            Some(Step::Fights {
                game: Game::EldenRing,
                boss: Some("Morgott, the Omen King".into())
            })
        );
        // Refused before anything is attached to.
        assert!(parse("record er maybe").is_err());
    }

    #[test]
    fn phases_are_listed_and_forced_by_name() {
        assert_eq!(
            parse("phases ds3").unwrap(),
            Some(Step::Phases {
                game: Game::DarkSouls3
            })
        );
        assert!(parse("phases").is_err());
        assert_eq!(
            parse("run er target-phase \"Phase 2.5\"").unwrap(),
            Some(Step::Run {
                game: Game::EldenRing,
                name: "target-phase".into(),
                value: Some("Phase 2.5".into())
            })
        );
    }

    #[test]
    fn flag_and_item_steps_parse() {
        assert_eq!(
            parse("flag ds1 16").unwrap(),
            Some(Step::Flag {
                game: Game::DarkSouls1,
                id: 16,
                value: None
            })
        );
        assert_eq!(
            parse("flag ds1 11210000 off").unwrap(),
            Some(Step::Flag {
                game: Game::DarkSouls1,
                id: 11210000,
                value: Some(false)
            })
        );
        assert!(parse("flag ds1 3 maybe").is_err());
        assert!(parse("flag ds1").is_err());
        assert_eq!(
            parse("item ds1 \"Homeward Bone\" 5").unwrap(),
            Some(Step::Item {
                game: Game::DarkSouls1,
                item: "Homeward Bone".into(),
                quantity: 5
            })
        );
        assert_eq!(
            parse("item ds1 Covenant of Artorias").unwrap(),
            Some(Step::Item {
                game: Game::DarkSouls1,
                item: "Covenant of Artorias".into(),
                quantity: 1
            })
        );
        // A lone number is the item id, not a count.
        assert_eq!(
            parse("item ds1 330").unwrap(),
            Some(Step::Item {
                game: Game::DarkSouls1,
                item: "330".into(),
                quantity: 1
            })
        );
        assert!(parse("item ds1").is_err());
    }

    #[test]
    fn overlay_steps_parse() {
        assert_eq!(
            parse("overlay ds1 test 30").unwrap(),
            Some(Step::Overlay {
                game: Game::DarkSouls1,
                action: "test 30".into()
            })
        );
        assert_eq!(
            parse("overlay er").unwrap(),
            Some(Step::Overlay {
                game: Game::EldenRing,
                action: "".into()
            })
        );
        assert!(parse("overlay ds1 explode").is_err());
        assert_eq!(
            parse("camera er move 0 1 -2").unwrap(),
            Some(Step::Camera {
                game: Game::EldenRing,
                action: "move 0 1 -2".into()
            })
        );
    }
}
