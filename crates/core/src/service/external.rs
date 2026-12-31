use super::*;

impl State {
    /// Agent commands: `@state`, `@progress`, `@hits on|off`, `@facts`, `@warp <target>`, `@flag <id> [on|off]`
    /// `@item <quantity> <name or id>`, `@damage start <seconds>|stop`, `@record [toggle|on|…]` and `@overlay <action>` (`@camera` runs in
    /// `serialized`, which owns the camera lock).
    async fn agent(&mut self, command: &crate::ipc::Command) -> Result<String> {
        let game: crate::maps::GameEdition = self.game.into();
        let value = match command.name.as_str() {
            "@state" => {
                let loaded = self.player_loaded();
                serde_json::json!({
                    "game": crate::route::game_id(self.game),
                    "pid": self.snapshot.pid,
                    "attached": self.snapshot.connection.is_some(),
                    "player_loaded": loaded,
                    "ready": self.ensure_ready().is_ok(),
                    "status": self.snapshot.status,
                    "position": self.snapshot.player,
                    "angle": self.snapshot.ds1_position.as_ref().map(|p| p.angle),
                    "ds2_transform": self.snapshot.ds2_transform,
                    "save_settings": self.keeper.held()
                        .collect::<std::collections::BTreeMap<_, _>>(),
                    "hits": {
                        "counting": match &self.snapshot.hits.counting {
                            crate::hits::Counting::Off => "off",
                            crate::hits::Counting::On => "on",
                            crate::hits::Counting::Failed(error) => error,
                        },
                        "hits": self.snapshot.hits.hits,
                        "runs": self.snapshot.hits.runs,
                        "play_time_ms": self.snapshot.hits.play_time,
                        "flags": self.snapshot.hits.flags.iter().rev().take(8)
                            .map(|(_, flag)| flag).collect::<Vec<_>>(),
                    },
                    "values": self.snapshot.values.iter().map(|(section, values)| {
                        let controls = catalog::controls(self.game, *section);
                        (section.label(), values.iter().zip(controls).filter_map(|(v, c)| {
                            v.as_ref().map(|v| (c.to_string(), v.clone()))
                        }).collect::<std::collections::BTreeMap<_, _>>())
                    }).collect::<std::collections::BTreeMap<_, _>>(),
                })
            }
            "@progress" => {
                self.ensure_ready()?;
                let pid = self.snapshot.pid.context("Attach first")?;
                let destinations: Vec<_> = crate::maps::warp::destinations(game)
                    .into_iter()
                    .filter(|d| d.automatic.is_some())
                    .collect();
                let watches: Vec<_> = destinations
                    .iter()
                    .map(|d| crate::maps::tracking::Watch {
                        place: crate::maps::PlaceRef {
                            pack_id: "catalog".into(),
                            place_id: d.id.clone(),
                        },
                        destination_id: d.id.clone(),
                    })
                    .collect();
                let live = crate::maps::tracking::observe(game, pid, &watches);
                serde_json::json!(
                    live.observations
                        .iter()
                        .zip(&destinations)
                        .map(|(o, d)| {
                            serde_json::json!({
                                "destination": d.id,
                                "name": d.name,
                                "kind": d.kind,
                                "state": o.state,
                            })
                        })
                        .collect::<Vec<_>>()
                )
            }
            "@hits" => {
                self.hits.wanted = command.value.as_deref() == Some("on");
                self.poll_hits();
                if let crate::hits::Counting::Failed(error) = &self.hits.feed.counting {
                    anyhow::bail!("{error}");
                }
                serde_json::json!({ "counting": self.hits.wanted })
            }
            "@phases" => {
                self.ensure_ready()?;
                let phases = target::phases(self.game)?;
                serde_json::json!({
                    "phases": (phases.iter())
                        .map(|phase| {
                            serde_json::json!({
                                "name": phase.name,
                                "now": phase.now,
                                "can_force": phase.can_force,
                                "on_hit": phase.on_hit,
                                "assumed": phase.assumed,
                            })
                        })
                        .collect::<Vec<_>>(),
                })
            }
            "@facts" => serde_json::to_value(self.facts()?)?,
            "@warp" => {
                let query = command.value.as_deref().context("Supply a warp target")?;
                let target = crate::maps::warp::find(game, query)?;
                self.map_warp(&target).await?;
                serde_json::json!({ "warped": target })
            }
            "@flag" => {
                self.ensure_ready()?;
                let value = command.value.as_deref().context("Supply a flag id")?;
                let mut words = value.split_whitespace();
                let id: u32 = words.next().context("Supply a flag id")?.parse()?;
                let state = words.next().map(|state| state == "on");
                serde_json::json!({ "flag": id, "set": self.event_flag(id, state)? })
            }
            "@item" => {
                self.ensure_ready()?;
                let value = command.value.as_deref().context("Supply an item")?;
                let (quantity, query) = value.split_once(' ').context("Supply an item")?;
                let items = library::entries(self.game, library::Library::Items);
                let by_name = |item: &library::Entry| item.name.eq_ignore_ascii_case(query);
                let index = items.iter().position(by_name).or_else(|| {
                    let id: u32 = query.parse().ok()?;
                    let items = darksouls1::resources::ITEMS;
                    let index = items.iter().position(|item| item.id == id);
                    index.filter(|_| self.game == Game::DarkSouls1)
                });
                let index =
                    index.with_context(|| format!("No {} item named {query:?}", self.game))?;
                library::execute(library::Action {
                    game: self.game,
                    library: library::Library::Items,
                    index,
                    operation: library::Operation::Spawn,
                    quantity: quantity.into(),
                    upgrade: String::new(),
                    modifier: None,
                    affinity: None,
                })
                .await?;
                serde_json::json!({ "spawned": items[index].name, "quantity": quantity.parse::<u32>()? })
            }
            "@damage" => match command.value.as_deref() {
                Some("stop") => self
                    .damage
                    .take()
                    .context("No hits are being collected")?
                    .finish()?,
                Some(value) if value.starts_with("start ") => {
                    self.ensure_ready()?;
                    let seconds = value["start ".len()..].parse()?;
                    let time = std::time::Duration::try_from_secs_f32(seconds)?;
                    // One that was interrupted never says stop.
                    self.damage.take_if(|damage| damage.is_abandoned());
                    ensure!(self.damage.is_none(), "Another agent is collecting hits");
                    self.damage = Some(crate::damage::Collector::start(self.game, time)?);
                    serde_json::json!({ "collecting": true })
                }
                _ => anyhow::bail!("Use start <seconds> or stop"),
            },
            "@record" => {
                self.record(command.value.as_deref())?;
                crate::fights::report::status(&self.fights.status())
            }
            "@bench" => {
                self.ensure_ready()?;
                let ticks: usize = command.value.as_deref().unwrap_or("200").parse()?;
                ensure!(
                    (1..=100_000).contains(&ticks),
                    "bench takes 1 to 100000 ticks"
                );
                let reads = veyveytool_games::remote_reads();
                let mut times = Vec::with_capacity(ticks);
                for _ in 0..ticks {
                    let start = std::time::Instant::now();
                    veyveytool_games::frame::scope(|| {
                        self.tick_game();
                        std::hint::black_box(target::read(self.game));
                    });
                    times.push(start.elapsed().as_secs_f64() * 1e6);
                }
                let reads = veyveytool_games::remote_reads() - reads;
                times.sort_by(f64::total_cmp);
                let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
                serde_json::json!({
                    "ticks": ticks,
                    "mean_us": times.iter().sum::<f64>() / ticks as f64,
                    "p50_us": at(0.5),
                    "p95_us": at(0.95),
                    "reads_per_tick": reads as f64 / ticks as f64,
                    "player_loaded": self.snapshot.player_loaded,
                })
            }
            #[cfg(feature = "overlay")]
            "@overlay" => crate::overlay::agent(
                self.game,
                command.value.as_deref().unwrap_or("status"),
                self.snapshot.player.map(|p| p.coords),
            )?,
            #[cfg(not(feature = "overlay"))]
            "@overlay" => anyhow::bail!("This build has no in-game overlay (feature `overlay`)"),
            other => anyhow::bail!("Unknown agent command {other}"),
        };
        Ok(value.to_string())
    }

    /// Switch recording fights as told, at once instead of with the next poll.
    fn record(&mut self, value: Option<&str>) -> Result<()> {
        if let Some(action) = crate::fights::hotkey::parse(value, &self.fights.status())? {
            self.fights.apply(action)?;
            let attached = self.snapshot.connection.is_some();
            self.fights.poll(attached.then_some(self.game));
        }
        Ok(())
    }

    /// Whether an event flag is set, after setting it to `state`.
    fn event_flag(&self, id: u32, state: Option<bool>) -> Result<bool> {
        Ok(match self.game {
            Game::DarkSouls1 => {
                use darksouls1::event::{get_event, set_event};
                state.map_or(Ok(()), |state| set_event(id, state))?;
                get_event(id)?
            }
            Game::DarkSouls2 => {
                use darksouls2::event::flags::{get_event_flag, set_event_flag};
                state.map_or(Ok(()), |state| set_event_flag(id, state))?;
                get_event_flag(id)?
            }
            Game::EldenRing => {
                use veyveytool_games::eldenring::event::{get_event, set_event};
                state.map_or(Ok(()), |state| set_event(id, state))?;
                get_event(id)?
            }
            other => anyhow::bail!("Event flags aren't supported for {other}"),
        })
    }

    pub(super) async fn external(
        &mut self,
        command: crate::ipc::Command,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
        deadline: std::time::Instant,
    ) -> Result<String> {
        ensure!(
            !cancelled.load(std::sync::atomic::Ordering::Acquire)
                && std::time::Instant::now() <= deadline,
            "Resident command expired before execution; no mutation was performed"
        );
        #[cfg(feature = "launch")]
        if matches!(command.name.as_str(), "@launch" | "@stop-game") {
            return self.external_launch(&command).await;
        }
        ensure!(
            command.game == crate::route::game_id(self.game) && self.snapshot.connection.is_some(),
            "Resident is not attached to the requested game"
        );
        ensure!(
            command.pid.is_none_or(|pid| self.snapshot.pid == Some(pid)),
            "Resident PID changed before execution"
        );
        if command.name.starts_with('@') {
            return self.agent(&command).await;
        }
        if command.name == crate::startup_spawn::COMMAND {
            let change = crate::startup_spawn::Change::parse(command.value.as_deref())?;
            return self.startup_spawn(self.game, change);
        }
        if command.name == crate::fights::hotkey::COMMAND
            && self.game == crate::fights::hotkey::GAME
        {
            self.record(Some(command.value.as_deref().unwrap_or("toggle")))?;
            return Ok(crate::fights::hotkey::announcement(&self.fights.status()).0);
        }
        ensure!(
            self.game != Game::DarkSouls1 || self.ds1.settings.global_hotkeys,
            "DS1 global command hotkeys are disabled in Utility"
        );
        if self.game == Game::DarkSouls1
            && let Some(action) =
                crate::hotkey::practice_action(&command.name, command.value.as_deref())?
        {
            self.practice(action).await?;
            return Ok(String::new());
        }
        let control = veyveytool_games::commands(self.game)
            .get_command(&command.name)
            .context("Unknown command; use command list")?;
        let operation = crate::action::prepare(control, command.value.clone())?;
        if self.game == Game::DarkSouls1 {
            self.ds1
                .execute_prepared(control, command.value.as_deref(), operation)?;
        } else {
            operation()?;
        }
        self.keeper.by_hand(self.game, &command.name);
        self.refresh_values();
        Ok(String::new())
    }
}
