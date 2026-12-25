//! `veyveytool agent damage`: every hit the game works out during some seconds.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use veyveytool_games::{Game, eldenring::damage};

/// The longest an agent may collect for. It ends by itself then, in case the
/// agent is gone.
pub const LONGEST: Duration = Duration::from_secs(600);

/// How many hits are printed. More might not fit into one reply to the agent.
const MOST: usize = 2000;

/// Reads hits on a thread of its own, since the game has room for few.
pub struct Collector {
    /// By when whoever started it wanted to have stopped it.
    until: Instant,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<damage::Batch>>>,
}

impl Collector {
    /// Collects until it is stopped, which should be after `time`.
    pub fn start(game: Game, time: Duration) -> Result<Self> {
        ensure!(
            game == Game::EldenRing,
            "Hits can only be read in Elden Ring"
        );
        let mut reader = damage::Reader::open()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let thread = std::thread::Builder::new()
            .name("veyveytool-damage".into())
            .spawn(move || {
                let end = Instant::now() + LONGEST;
                let mut all = damage::Batch::default();
                loop {
                    // Looked at before reading, so the last hits aren't left behind.
                    let last = stopping.load(Ordering::Acquire) || Instant::now() >= end;
                    let batch = reader.take()?;
                    all.lost += batch.lost;
                    all.hits.extend(batch.hits);
                    if last {
                        return Ok(all);
                    }
                    std::thread::sleep(Duration::from_micros(500));
                }
            })?;
        Ok(Self {
            until: Instant::now() + time,
            stop,
            thread: Some(thread),
        })
    }

    /// Whether whoever started it went away without stopping it.
    pub fn is_abandoned(&self) -> bool {
        const LATE: Duration = Duration::from_secs(2);
        Instant::now() > self.until + LATE
    }

    /// Takes the hook out of the game and returns what was read.
    pub fn finish(mut self) -> Result<Value> {
        self.end()
            .context("Nothing was collected")?
            .map(|batch| to_json(&batch))
    }

    fn end(&mut self) -> Option<Result<damage::Batch>> {
        self.stop.store(true, Ordering::Release);
        let ended = self.thread.take()?.join();
        Some(ended.unwrap_or_else(|_| Err(anyhow::anyhow!("Reading hits failed"))))
    }
}

impl Drop for Collector {
    fn drop(&mut self) {
        self.end();
    }
}

fn to_json(batch: &damage::Batch) -> Value {
    let party = |party: &damage::Party| json!({ "handle": format!("{:#x}", party.handle), "npc_param": party.npc_param });
    let hits: Vec<_> = batch
        .hits
        .iter()
        .take(MOST)
        .map(|hit| {
            json!({
                "number": hit.number,
                "frame_began": hit.frame_began,
                "victim": party(&hit.victim),
                "victim_hp": hit.victim_hp,
                "attacker": hit.attacker.as_ref().map(party),
                "attack": hit.attack(),
                "player_attack": hit.player_table(),
                "landed": hit.landed(),
                "damage": hit.damage(),
                "stamina_damage": hit.stamina_damage(),
                "damage_level": hit.damage_level(),
                "caller": format!("{:#x}", hit.caller),
            })
        })
        .collect();
    json!({ "hits": hits, "omitted": batch.hits.len() - hits.len(), "lost": batch.lost })
}
