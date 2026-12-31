//! Reads Elden Ring once per frame while a boss fight goes on.
use super::{Part, Shared, State, writer::Backlog, writer::Message};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{SendError, Sender},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use veyveytool_fights::{
    Ticks,
    record::{Player, Setup, Tool, Value},
    recorder::{Being, Pick, Playing, Projectile, Recorder, Seen, Step, Strike, Who},
};
use veyveytool_game::command::ToggleCommand;
use veyveytool_games::{
    attached,
    eldenring::{
        self, damage,
        fight::{self, Character, Identity, Switches},
        player::ChrDbgOffset,
        player::InfinitePoise,
        target::NoStagger,
    },
};

/// How often the game is asked whether a fight began.
const IDLE: Duration = Duration::from_millis(10);
/// How often a fight is asked for a new frame. Far more often than there are
/// frames, so each is read right after it was finished.
const BUSY: Duration = Duration::from_micros(500);
/// What rarely changes is read once in this many frames.
const RARELY: u32 = 60;
/// How often to look whether hits still arrive.
const CONNECTED: Duration = Duration::from_secs(1);
/// Without a new frame for this long, the game is asked anyway whether the
/// player is still there.
const STUCK: Duration = Duration::from_millis(500);
/// A fight that can't be read for this long isn't just loading or changing.
const UNREADABLE: Ticks = 2 * 10_000_000;

/// What is known about the acts that AIs picked, to notice when they pick again.
#[derive(Clone, Default)]
struct Picks {
    /// The act that each AI picked last, and what it drew then.
    last: HashMap<u64, (u8, Option<u32>)>,
    /// How many acts of a sequence a boss was made to pick so far.
    sequence: u32,
    /// The act that a boss was made to pick from it since the last frame.
    from_sequence: Option<u8>,
    /// The same for each boss, until it picks another one.
    sequenced: HashMap<u64, u8>,
}

/// Reads frames, and remembers what makes reading the next one easier.
#[derive(Default)]
pub(super) struct Sampler {
    recorder: Recorder,
    /// Where each character was found.
    places: HashMap<u64, u64>,
    /// Those that weren't loaded, with the frame they were looked for in.
    missing: HashMap<u64, u32>,
    picks: Picks,
    /// The animation updates seen last of the player.
    updates: Option<(u32, u32)>,
    boss: Option<Identity>,
    frames: u32,
    no_stagger: bool,
    infinite_poise: bool,
    /// Frames since the last one that was stored.
    skipped: u32,
    /// Since when the fight can't be read.
    unread: Option<Ticks>,
    /// It has seen the game without a fight, so the next one is seen from its
    /// start.
    waited: bool,
}

impl Sampler {
    pub fn run(
        &mut self,
        mut hits: damage::Reader,
        stop: &AtomicBool,
        writer: &Sender<Message>,
        shared: &Shared,
        backlog: &Backlog,
    ) {
        let mut last: Ticks = 0;
        let mut since = Instant::now();
        let mut connected = Instant::now();
        let mut batch = damage::Batch::default();
        while !stop.load(Ordering::Acquire) {
            let busy = self.recorder.ongoing();
            if connected.elapsed() >= CONNECTED {
                connected = Instant::now();
                match hits.is_connected() {
                    Ok(true) => shared.report(Part::Hits, Ok(())),
                    Ok(false) => {
                        let opened = damage::Reader::open().context("Hits can't be read");
                        shared.report(Part::Hits, opened.map(|new| hits = new));
                        // How many went by meanwhile isn't known.
                        batch.lost += 1;
                    }
                    Err(_) => {}
                }
            }
            // More often than once per frame, because the game only keeps a few.
            // They also come before the rest, which then already includes them.
            if busy && let Ok(more) = hits.take() {
                batch.hits.extend(more.hits);
                batch.lost += more.lost;
            }
            let Ok(clock) = fight::frame_ended() else {
                std::thread::sleep(IDLE);
                continue;
            };
            if clock == last && since.elapsed() < STUCK {
                std::thread::sleep(if busy { BUSY } else { IDLE });
                continue;
            }
            last = clock;
            since = Instant::now();
            if !busy {
                let fighting = fight::is_fighting();
                if !fighting.as_ref().is_ok_and(|fighting| *fighting) {
                    self.waited |= fighting.is_ok();
                    self.unread = None;
                    std::thread::sleep(IDLE);
                    continue;
                }
                self.forget();
                // Hits before the fight don't belong to it.
                let _ = hits.take();
                batch = damage::Batch::default();
            }
            let named = self.boss.is_some();
            let Some(step) = self.next(clock, std::mem::take(&mut batch), shared) else {
                std::thread::sleep(BUSY);
                continue;
            };
            if step.began {
                shared.get().state = State::Recording {
                    boss: None,
                    since: Instant::now(),
                };
            }
            let boss = self.boss.clone().filter(|_| !named);
            if let Some(boss) = &boss
                && let State::Recording { boss: name, .. } = &mut shared.get().state
            {
                *name = Some(boss.name.clone());
            }
            let ended = step.ended;
            match send(step, boss, !self.waited, writer, backlog) {
                Ok(true) => {}
                // The disk is too slow for all of them.
                Ok(false) => self.skipped += 1,
                Err(_) => return,
            }
            if ended {
                shared.get().state = State::Waiting;
            }
        }
        if self.recorder.ongoing()
            && let Ok(more) = hits.take()
        {
            batch.hits.extend(more.hits);
            batch.lost += more.lost;
        }
        let strikes = batch.hits.into_iter().map(strike).collect();
        let lost = batch.lost as u32;
        let mut step = (self.recorder).keep_strikes(last, strikes, lost, self.skipped);
        if let Some(noted) = self.recorder.interrupt(last) {
            step.events.push(noted.into());
            step.ended = true;
            let _ = send(step, None, false, writer, backlog);
        }
    }

    /// Nothing of the last fight says anything about the next one.
    fn forget(&mut self) {
        self.places.clear();
        self.missing.clear();
        self.picks.last.clear();
        self.picks.sequenced.clear();
        self.updates = None;
        self.boss = None;
        self.frames = 0;
        self.skipped = 0;
    }

    /// Reads the frame that ended at `clock`, with the hits since the last one.
    /// `None` when there is nothing in it for a fight.
    fn next(&mut self, clock: Ticks, batch: damage::Batch, shared: &Shared) -> Option<Step> {
        let strikes = batch.hits.into_iter().map(strike).collect();
        let lost = batch.lost as u32;
        let picks = self.picks.clone();
        match self.look(clock) {
            Ok(seen) => {
                self.skipped = 0;
                self.frames += 1;
                let step = self.recorder.see(&seen, strikes, lost);
                // The problem of an earlier fight can still be there.
                if self.unread.take().is_some() || step.began {
                    shared.report(Part::Reading, Ok(()));
                }
                Some(step)
            }
            // This happens for a moment while the game loads or changes something.
            Err(error) => {
                let since = *self.unread.get_or_insert(clock);
                if clock.saturating_sub(since) >= UNREADABLE {
                    let error = error.context("The fight can't be read");
                    shared.report(Part::Reading, Err(error));
                }
                // What they picked is still new in the next frame.
                self.picks = picks;
                self.skipped += 1;
                self.recorder
                    .ongoing()
                    .then(|| self.recorder.keep_strikes(clock, strikes, lost, 0))
            }
        }
    }

    fn look(&mut self, clock: Ticks) -> Result<Seen> {
        let mut seen = Seen {
            at: clock,
            fighting: fight::is_fighting()?,
            joined_late: !self.waited,
            skipped: self.skipped,
            ..Seen::default()
        };
        let Some(player_at) = fight::player()? else {
            return Ok(seen);
        };
        seen.player_loaded = true;
        seen.cutscene = fight::in_cutscene().unwrap_or(false);
        if self.frames.is_multiple_of(RARELY) {
            self.no_stagger = NoStagger.is().unwrap_or(false);
            self.infinite_poise = InfinitePoise.is().unwrap_or(false);
        }
        let switches = Switches::read()?;
        let player = fight::character(player_at)?;
        // Each update starts where the last one ended, so a gap means that at
        // least one frame wasn't seen.
        if self.updates.is_some_and(|last| {
            last != player.updates && last.1 != player.updates.0 && seen.skipped == 0
        }) {
            seen.skipped = 1;
        }
        self.updates = Some(player.updates);
        let only = fight::player_only(player_at)?;
        let mut you = self.being(&player, true, &switches);
        you.locked_on = only.locked_on;
        add_setup(&mut you.values, &only);
        add_tool(
            &mut you.values,
            Tool::InfinitePoise,
            self.infinite_poise.into(),
        );
        let speed = thousandths(switches.speed);
        add_tool(&mut you.values, Tool::GameSpeed, speed);
        seen.beings.push(you);

        let (picked, act) = fight::forced_sequence().unwrap_or((self.picks.sequence, 0));
        let is_new = picked != self.picks.sequence && picked > 0;
        self.picks.from_sequence = is_new.then_some(act);
        self.picks.sequence = picked;

        let bars = fight::bars()?;
        let mut wanted: Vec<u64> = bars.iter().map(|bar| bar.handle).collect();
        for key in self.recorder.taking_part() {
            if !wanted.contains(&key) {
                wanted.push(key);
            }
        }
        // In the same order in every frame.
        wanted.sort_unstable();
        for handle in wanted {
            if handle == player.handle {
                continue;
            }
            let Some(at) = self.find(handle) else {
                continue;
            };
            // One that is just being unloaded is gone.
            if let Ok(character) = fight::character(at)
                && character.handle == handle
            {
                let being = self.being(&character, false, &switches);
                seen.beings.push(being);
            }
        }
        if self.boss.is_none()
            && let Some(being) = bars
                .first()
                .and_then(|bar| seen.beings.iter().find(|b| b.who.key == bar.handle))
        {
            let entity = fight::bar_entity().unwrap_or(0);
            self.boss = Some(fight::identify(being.who.param, being.who.model, entity));
        }
        seen.defeated = self
            .boss
            .as_ref()
            .and_then(|boss| fight::is_defeated(boss.defeat_flag?).ok());
        seen.bars = bars.iter().map(|bar| (bar.handle, bar.name)).collect();
        let (projectiles, complete) = fight::projectiles()?;
        seen.more_projectiles = !complete;
        seen.projectiles = projectiles
            .into_iter()
            .map(|projectile| Projectile {
                key: projectile.handle,
                id: projectile.id,
                owner: projectile.owner,
                position: projectile.position,
            })
            .collect();
        ensure!(
            fight::player()? == Some(player_at) && fight::is(player_at, player.handle),
            "The player changed while the frame was read"
        );
        Ok(seen)
    }

    /// Where a character is, when it is loaded.
    fn find(&mut self, handle: u64) -> Option<u64> {
        if let Some(&at) = self.places.get(&handle)
            && fight::is(at, handle)
        {
            return Some(at);
        }
        self.places.remove(&handle);
        if let Some(looked) = self.missing.get(&handle)
            && self.frames < looked + RARELY / 2
        {
            return None;
        }
        match fight::find(handle).ok().flatten() {
            Some(at) => {
                self.missing.remove(&handle);
                self.places.insert(handle, at);
                Some(at)
            }
            None => {
                self.missing.insert(handle, self.frames);
                None
            }
        }
    }

    fn being(&mut self, character: &Character, is_player: bool, switches: &Switches) -> Being {
        let pick = character
            .ai
            .filter(|ai| {
                // Someone seen for the first time can have picked already.
                let pick = (ai.act, ai.drawn);
                self.picks.last.insert(character.handle, pick) != Some(pick) && ai.act != 0
            })
            .inspect(|ai| {
                match self.picks.from_sequence.filter(|act| *act == ai.act) {
                    Some(act) => self.picks.sequenced.insert(character.handle, act),
                    None => self.picks.sequenced.remove(&character.handle),
                };
            })
            .map(|ai| Pick {
                act: ai.act,
                memory: fight::memory(&ai).unwrap_or_default(),
            });
        Being {
            who: Who {
                key: character.handle,
                model: character.model,
                param: character.npc_param,
            },
            is_player,
            block: character.block,
            position: character.position,
            facing: character.facing,
            hp: character.hp,
            stamina: character.stamina,
            poise: character.poise,
            stance: character.stance,
            actions: character.actions,
            update: character.updates,
            playing: character
                .animations
                .iter()
                .map(|playing| Playing {
                    id: playing.id,
                    from: playing.from,
                    to: playing.to,
                    length: playing.length,
                })
                .collect(),
            pick,
            locked_on: None,
            values: self.values(character, is_player, switches),
        }
    }

    fn values(
        &self,
        character: &Character,
        is_player: bool,
        switches: &Switches,
    ) -> Vec<(Value, i64, i64)> {
        let mut values = vec![
            (Value::MaxHp, 0, character.max_hp.into()),
            (Value::Grab, 0, character.grab.into()),
            (Value::PoiseBroken, 0, character.stance_broken.into()),
            (Value::Requests, 0, character.requests as i64),
            (Value::Queued, 0, character.queued as i64),
            (Value::Riding, 0, character.riding.into()),
            (Value::Guard, 0, character.guard.into()),
        ];
        for (i, &left) in character.buildup.iter().enumerate() {
            // The second half is the most of each.
            let detail = if i < 7 { i } else { 100 + i - 7 };
            values.push((Value::Buildup, detail as i64, left.into()));
        }
        values.extend(
            character
                .effects
                .iter()
                .map(|&effect| (Value::Effect, effect.into(), 1)),
        );
        let is = |switch| switches.is(switch);
        let cheats = &character.cheats;
        let mut tool = |tool, on: bool| add_tool(&mut values, tool, on.into());
        tool(
            Tool::NoDeath,
            cheats.no_death
                || is(ChrDbgOffset::AllNoDeath)
                || is_player && is(ChrDbgOffset::PlayerNoDeath),
        );
        tool(
            Tool::NoDamage,
            cheats.no_damage || is(ChrDbgOffset::AllNoDamage),
        );
        tool(Tool::NoHit, cheats.no_hit || is(ChrDbgOffset::AllNoHit));
        if is_player {
            tool(Tool::OneShot, is(ChrDbgOffset::OneShot));
            tool(Tool::InfiniteStamina, is(ChrDbgOffset::InfiniteStamina));
            tool(Tool::InfiniteFp, is(ChrDbgOffset::InfiniteFp));
            tool(
                Tool::InfiniteConsumables,
                is(ChrDbgOffset::InfiniteConsumables),
            );
            tool(
                Tool::Unnoticed,
                is(ChrDbgOffset::Hidden) || is(ChrDbgOffset::Silent),
            );
        } else {
            tool(
                Tool::NoAttack,
                cheats.no_attack || is(ChrDbgOffset::AllNoAttack),
            );
            tool(Tool::NoMove, cheats.no_move || is(ChrDbgOffset::AllNoMove));
            tool(Tool::NoAi, cheats.no_ai || is(ChrDbgOffset::AllDisableAi));
            tool(Tool::NoStagger, self.no_stagger);
            let forced = character.ai.map_or(0, |ai| ai.forced);
            let sequenced = self.picks.sequenced.get(&character.handle);
            let forced = sequenced.copied().unwrap_or(forced);
            add_tool(&mut values, Tool::ForcedAct, forced.into());
        }
        add_tool(&mut values, Tool::AnimationSpeed, thousandths(cheats.speed));
        values
    }
}

/// Who is played, to find out from which save.
fn player() -> Option<Player> {
    let name = eldenring::player::player_game_data().ok()?.name();
    let play_time = eldenring::utility::play_time().ok()?;
    Some(Player { name, play_time })
}

/// Hands a frame on, and says whether there was room for its positions. `boss`
/// is who the fight is against, once that is known.
fn send(
    step: Step,
    boss: Option<Identity>,
    joined_late: bool,
    writer: &Sender<Message>,
    backlog: &Backlog,
) -> Result<bool, SendError<Message>> {
    if step.began {
        writer.send(Message::Began {
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_millis() as i64),
            game_version: attached::game_version()
                .map(|version| version.to_string())
                .unwrap_or_default(),
            player: player(),
            joined_late,
        })?;
    }
    if let Some(boss) = boss {
        writer.send(Message::Boss(boss))?;
    }
    if !step.events.is_empty() {
        writer.send(Message::Events(step.events))?;
    }
    let mut has_room = true;
    if let Some(frame) = step.frame {
        has_room = backlog.add();
        if has_room {
            writer.send(Message::Frame(frame))?;
        }
    }
    if step.ended {
        writer.send(Message::Ended)?;
    }
    Ok(has_room)
}

fn add_tool(values: &mut Vec<(Value, i64, i64)>, tool: Tool, now: i64) {
    values.push((Value::Tool, tool as i64, now));
}

/// How a speed is stored: 0 when it is normal.
fn thousandths(speed: f32) -> i64 {
    match (speed * 1000.).round() as i64 {
        1000 => 0,
        // Standing still isn't the normal speed.
        0 => 1,
        other => other,
    }
}

fn add_setup(values: &mut Vec<(Value, i64, i64)>, player: &fight::Player) {
    let [
        vigor,
        mind,
        endurance,
        strength,
        dexterity,
        intelligence,
        faith,
        arcane,
    ] = player.attributes;
    let setup = [
        (Setup::Level, player.level),
        (Setup::Vigor, vigor),
        (Setup::Mind, mind),
        (Setup::Endurance, endurance),
        (Setup::Strength, strength),
        (Setup::Dexterity, dexterity),
        (Setup::Intelligence, intelligence),
        (Setup::Faith, faith),
        (Setup::Arcane, arcane),
        (Setup::ScadutreeBlessing, player.scadutree.into()),
        (Setup::SpiritAshBlessing, player.spirit_ash.into()),
        (Setup::Cycle, player.cycle),
        (Setup::GreatRune, player.great_rune.into()),
        (Setup::HpFlasks, player.hp_flasks.into()),
        (Setup::FpFlasks, player.fp_flasks.into()),
        (Setup::Grip, player.grip),
        (Setup::LeftWeapon, player.left),
        (Setup::RightWeapon, player.right),
    ];
    values.extend(
        setup
            .into_iter()
            .map(|(what, now)| (Value::Setup, what as i64, now.into())),
    );
    values.extend(
        player
            .equipment
            .iter()
            .enumerate()
            .map(|(slot, &item)| (Value::Equipment, slot as i64, item.into())),
    );
}

fn strike(hit: damage::Hit) -> Strike {
    let who = |party: damage::Party| Who {
        key: party.handle,
        model: fight::model(party.address, party.handle).unwrap_or(0),
        param: party.npc_param,
    };
    Strike {
        at: hit.frame_began,
        attacker: hit.attacker.map(who),
        victim: who(hit.victim),
        hp_after: hit.victim_hp,
        attack: hit.attack(),
        player_table: hit.player_table(),
        landed: hit.landed(),
        damage: hit.damage(),
        stamina_damage: hit.stamina_damage(),
        stagger: hit.damage_level(),
        caller: hit.caller,
        switches: hit.switches,
        record: hit.record.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_memory::{
        game_version::{EldenRingVersion, GameVersion},
        testing::FakeGame,
    };

    #[test]
    fn a_fight_that_stays_unreadable_is_a_problem_until_it_can_be_read() {
        const SECOND: Ticks = 10_000_000;
        const GAME_DATA_MAN: u64 = 0x1_43d6_4fb8;
        const WORLD_CHR_MAN: u64 = 0x1_43d6_d018;
        let [data, world, nowhere] = [0x1000_0000u64, 0x2000_0000, 0x3000_0000];
        let shared = Shared::default();
        let mut sampler = Sampler::default();
        let mut problem_at = |seconds, player: u64| {
            let version = GameVersion::EldenRing(EldenRingVersion::Version2_7_2);
            let mut game = FakeGame::new(version);
            game.put(GAME_DATA_MAN, data).put(data + 0xc0, 1u8);
            game.put(WORLD_CHR_MAN, world).put(world + 0x1e508, player);
            game.run(|| sampler.next(seconds * SECOND, damage::Batch::default(), &shared));
            shared.get().problem().cloned()
        };
        assert_eq!(problem_at(100, nowhere), None);
        assert_eq!(problem_at(101, nowhere), None);
        let problem = problem_at(103, nowhere).unwrap();
        assert!(problem.starts_with("The fight can't be read"), "{problem}");
        // Without a player there is nothing that could fail.
        assert_eq!(problem_at(104, 0), None);
    }
}
