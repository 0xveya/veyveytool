//! Turns what a game shows frame by frame into the events and the movement of
//! an attempt.
use crate::{
    Ticks,
    attempt::{Bar, Mark, Moment, Noted, Watcher},
    contact::{Contact, PLAYER},
    movement::{self, Field, Row},
    record::{Event, Kind, Thing, Timed, Value},
};
use std::collections::{HashMap, HashSet, VecDeque};

/// Someone in a frame, by a key that stays the same while they are loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Who {
    pub key: u64,
    pub model: u32,
    pub param: u32,
}

/// One animation in the last update of a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playing {
    pub id: i32,
    /// Seconds into it before and after the update.
    pub from: f32,
    pub to: f32,
    pub length: f32,
}

/// A boss's choice of what to do next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    pub act: u8,
    pub memory: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Being {
    pub who: Who,
    pub is_player: bool,
    pub block: u32,
    pub position: [f32; 3],
    /// Radians from +z towards +x.
    pub facing: f32,
    pub hp: i32,
    pub stamina: i32,
    pub poise: f32,
    pub stance: f32,
    pub actions: u64,
    /// Which update of the game `playing` belongs to.
    pub update: (u32, u32),
    pub playing: Vec<Playing>,
    /// Set in the frame in which it picked.
    pub pick: Option<Pick>,
    /// The key of who it locked on to.
    pub locked_on: Option<u64>,
    /// All other values that aren't 0, with their detail.
    pub values: Vec<(Value, i64, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projectile {
    pub key: u64,
    pub id: u32,
    /// The key of who shot it.
    pub owner: u64,
    pub position: [f32; 3],
}

/// One frame of the game. While no fight goes on, nobody has to be in it.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// In the game's own clock.
    pub at: Ticks,
    pub fighting: bool,
    /// See [`Moment::joined_late`].
    pub joined_late: bool,
    pub player_loaded: bool,
    pub cutscene: bool,
    /// See [`Moment::defeated`].
    pub defeated: Option<bool>,
    /// The key of who has a health bar, and the name on it.
    pub bars: Vec<(u64, i32)>,
    pub beings: Vec<Being>,
    pub projectiles: Vec<Projectile>,
    /// There can be more of them that couldn't be read.
    pub more_projectiles: bool,
    /// At least this many frames were missed right before this one.
    pub skipped: u32,
}

/// A contact as the game reports it.
#[derive(Clone, Debug)]
pub struct Strike {
    /// When the frame it happened in began, in the game's own clock.
    pub at: Ticks,
    pub attacker: Option<Who>,
    pub victim: Who,
    pub hp_after: i32,
    pub attack: u32,
    pub player_table: bool,
    pub landed: bool,
    pub damage: i32,
    pub stamina_damage: i32,
    pub stagger: u8,
    pub caller: u32,
    pub switches: u32,
    pub record: Vec<u8>,
}

/// What a frame adds to an attempt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// An attempt begins with this step.
    pub began: bool,
    pub events: Vec<Timed>,
    pub frame: Option<movement::Frame>,
    /// This is the attempt's last step.
    pub ended: bool,
}

/// What was last seen of someone.
#[derive(Debug, Default)]
struct Last {
    update: Option<(u32, u32)>,
    playing: Vec<Playing>,
    /// The place in `playing` of the animation the others play over.
    main: Option<usize>,
    values: HashMap<(Value, i64), i64>,
    /// The values that are only looked at every [`OFTEN`], with the time.
    sampled: Option<(Ticks, [(Value, i64); 5])>,
    /// Their health after each of the last frames and hits, with the time.
    hp: VecDeque<(Ticks, i32)>,
    gone: bool,
}

/// How often values that change in almost every frame are noted.
pub const OFTEN: Ticks = 1_000_000;

/// How many entries of [`Last::hp`] are kept. Hits arrive at most a few frames
/// late.
const HP_KEPT: usize = 32;

#[derive(Debug, Default)]
pub struct Recorder {
    watcher: Watcher,
    /// When the attempt began, in the game's own clock.
    start: Ticks,
    things: HashMap<u64, u32>,
    kinds: Vec<Kind>,
    last: HashMap<u32, Last>,
    in_the_air: HashSet<u64>,
}

impl Recorder {
    /// Whether an attempt goes on, so that everyone in it should be in
    /// [`Seen`].
    pub fn ongoing(&self) -> bool {
        self.watcher.ongoing()
    }

    /// The keys of the characters that took part so far, without the player.
    pub fn taking_part(&self) -> impl Iterator<Item = u64> {
        self.things
            .iter()
            .filter(|&(_, &number)| matches!(self.kinds[number as usize], Kind::Boss | Kind::Other))
            .map(|(&key, _)| key)
    }

    /// Adds a frame and the contacts since the last one. `lost` contacts
    /// happened but couldn't be read.
    pub fn see(&mut self, seen: &Seen, strikes: Vec<Strike>, lost: u32) -> Step {
        let mut step = Step::default();
        if self.watcher.ongoing() {
            step = self.keep_strikes(seen.at, strikes, lost, seen.skipped);
        } else if seen.fighting && seen.player_loaded {
            *self = Self {
                start: seen.at,
                ..Self::default()
            };
            step.began = true;
        } else {
            return step;
        }
        let at = self.since(seen.at);
        // Everyone gets a number before anything refers to it, but nothing
        // comes before the attempt's beginning.
        let mut events = Vec::new();
        for being in &seen.beings {
            let kind = if being.is_player {
                Kind::Player
            } else if seen.bars.iter().any(|&(key, _)| key == being.who.key) {
                Kind::Boss
            } else {
                Kind::Other
            };
            self.number(being.who, kind, None, at, &mut events);
        }
        let player_hp = seen.player_loaded.then(|| {
            seen.beings
                .iter()
                .find(|being| being.is_player)
                .map_or(i32::MAX, |player| player.hp)
        });
        // The bar can go away in the same frame in which its health runs out, so
        // whoever had one is still looked at.
        let bars = seen
            .beings
            .iter()
            .filter_map(|being| {
                let thing = self.things[&being.who.key];
                let bar = seen.bars.iter().find(|&&(key, _)| key == being.who.key);
                (self.kinds[thing as usize] == Kind::Boss).then(|| Bar {
                    thing,
                    name: bar.map(|&(_, name)| name),
                    hp: being.hp,
                })
            })
            .collect();
        let marks = self.watcher.see(&Moment {
            at,
            fighting: seen.fighting,
            joined_late: seen.joined_late,
            bars,
            player_hp,
            cutscene: seen.cutscene,
            defeated: seen.defeated,
        });
        let began = marks
            .iter()
            .take_while(|noted| noted.mark == Mark::Began)
            .count();
        step.events
            .extend(marks[..began].iter().copied().map(Timed::from));
        step.events.append(&mut events);
        step.events
            .extend(marks[began..].iter().copied().map(Timed::from));

        let mut rows = Vec::with_capacity(seen.beings.len() + seen.projectiles.len());
        for being in &seen.beings {
            rows.push(self.being(being, at, seen, &mut step.events));
        }
        self.unloaded(seen, at, &mut step.events);
        self.projectiles(seen, at, &mut step.events, &mut rows);
        step.frame = Some(movement::Frame {
            at,
            skipped: seen.skipped,
            rows,
        });
        step.ended = !self.watcher.ongoing();
        step
    }

    /// Adds only the contacts since the last frame, when the frame itself can't
    /// be read. Nothing is concluded from that: nobody left or got up again.
    /// The next frame that is read says how many were `skipped`.
    pub fn keep_strikes(
        &mut self,
        at: Ticks,
        strikes: Vec<Strike>,
        lost: u32,
        skipped: u32,
    ) -> Step {
        let mut step = Step::default();
        if !self.watcher.ongoing() {
            return step;
        }
        if lost > 0 || skipped > 0 {
            step.events.push(Timed {
                at: self.since(at),
                event: Event::Missed {
                    hits: lost,
                    frames: skipped,
                },
            });
        }
        for strike in strikes {
            self.strike(strike, &mut step.events);
        }
        step
    }

    /// Ends an attempt that goes on, because recording stops. `at` is in the
    /// game's own clock.
    pub fn interrupt(&mut self, at: Ticks) -> Option<Noted> {
        let at = self.since(at);
        self.watcher.interrupt(at)
    }

    /// A time of the game's clock in the attempt's.
    pub fn since(&self, at: Ticks) -> Ticks {
        at.saturating_sub(self.start)
    }

    fn number(
        &mut self,
        who: Who,
        kind: Kind,
        owner: Option<u32>,
        at: Ticks,
        events: &mut Vec<Timed>,
    ) -> u32 {
        // The player is always the first, also when a contact comes before them.
        if self.kinds.is_empty() && kind != Kind::Player {
            self.kinds.push(Kind::Player);
        }
        let known = self.things.get(&who.key).copied();
        let number = match known {
            // Someone who got a health bar only later is a boss from then on.
            // One whose bar is gone stays one.
            Some(number) if kind != Kind::Boss || self.kinds[number as usize] == Kind::Boss => {
                return number;
            }
            Some(number) => number,
            None if kind == Kind::Player => PLAYER,
            None => self.kinds.len() as u32,
        };
        match self.kinds.get_mut(number as usize) {
            Some(known) => *known = kind,
            None => self.kinds.push(kind),
        }
        self.things.insert(who.key, number);
        events.push(Timed {
            at,
            event: Event::Thing(Thing {
                number,
                kind,
                model: who.model,
                param: who.param,
                owner,
            }),
        });
        number
    }

    fn strike(&mut self, strike: Strike, events: &mut Vec<Timed>) {
        let at = self.since(strike.at);
        let attacker = strike
            .attacker
            .map(|who| self.number(who, Kind::Other, None, at, events));
        let victim = self.number(strike.victim, Kind::Other, None, at, events);
        let hp = &mut self.last.entry(victim).or_default().hp;
        // The game begins a frame before it has finished the one before, and hits
        // can arrive late. So what was seen after this frame began can be from
        // before the hit or from after it, when there wasn't more left than now.
        let before = hp
            .iter()
            .rev()
            .find(|&&(time, hp)| time <= at || hp > strike.hp_after);
        let hp_before = before.map(|&(_, hp)| hp);
        remember(hp, at, strike.hp_after);
        events.push(Timed {
            at,
            event: Event::Contact(Contact {
                attacker,
                victim,
                attack: strike.attack,
                player_table: strike.player_table,
                landed: strike.landed,
                damage: strike.damage,
                stamina_damage: strike.stamina_damage,
                stagger: strike.stagger,
                hp_before,
                caller: strike.caller,
                switches: strike.switches,
                record: strike.record,
            }),
        });
    }

    fn being(&mut self, being: &Being, at: Ticks, seen: &Seen, events: &mut Vec<Timed>) -> Row {
        let thing = self.things[&being.who.key];
        let locked_on = being.locked_on.map_or(0, |key| {
            self.things.get(&key).map_or(-1, |&thing| thing.into())
        });
        let player = seen.beings.iter().find(|being| being.is_player);
        let (distance, angle) = player.map_or((0., 0.), |player| place(being, player));
        let last = self.last.entry(thing).or_default();
        remember(&mut last.hp, at, being.hp);
        last.animate(thing, being, at, events);
        if let Some(pick) = &being.pick {
            events.push(Timed {
                at,
                event: Event::Act {
                    thing,
                    act: pick.act,
                    distance,
                    angle,
                    memory: pick.memory.clone(),
                },
            });
        }
        let own = [
            (Value::Hp, 0, i64::from(being.hp)),
            (Value::LockedOn, 0, locked_on),
            (Value::Actions, 0, being.actions as i64),
        ];
        let sampled = match last.sampled {
            Some((then, sampled)) if at.saturating_sub(then) < OFTEN => sampled,
            _ => {
                let scaled = |value: f32, scale: f32| (value * scale).round() as i64;
                [
                    (Value::Stamina, being.stamina.into()),
                    (Value::Distance, scaled(distance, 100.)),
                    // The player isn't anywhere from themselves.
                    (
                        Value::Angle,
                        if being.is_player {
                            0
                        } else {
                            scaled(angle, 1000.)
                        },
                    ),
                    (Value::Stance, scaled(being.stance, 100.)),
                    (Value::Poise, scaled(being.poise, 100.)),
                ]
            }
        };
        if last.sampled.is_none_or(|(_, before)| before != sampled) {
            last.sampled = Some((at, sampled));
        }
        let values = own
            .into_iter()
            .chain(sampled.map(|(value, now)| (value, 0, now)))
            .chain(being.values.iter().copied());
        last.compare(thing, values, at, events);

        let mut row = Row::new(thing);
        row.set(Field::Block, being.block);
        for (field, value) in [Field::X, Field::Y, Field::Z]
            .into_iter()
            .zip(being.position)
        {
            row.set_f32(field, value);
        }
        row.set_f32(Field::Angle, being.facing);
        row.set(Field::Hp, being.hp as u32);
        row.set(Field::Stamina, being.stamina as u32);
        row.set_f32(Field::Poise, being.poise);
        row.set_f32(Field::Stance, being.stance);
        if let Some(playing) = last.main.map(|main| last.playing[main]) {
            row.set(Field::Animation, playing.id as u32);
            row.set_f32(Field::AnimationTime, playing.to);
        }
        row.set(Field::ActionLow, being.actions as u32);
        row.set(Field::ActionHigh, (being.actions >> 32) as u32);
        row
    }

    /// Notes who was there and isn't any more.
    fn unloaded(&mut self, seen: &Seen, at: Ticks, events: &mut Vec<Timed>) {
        for (key, thing) in &self.things {
            if self.kinds[*thing as usize] == Kind::Projectile {
                continue;
            }
            let Some(last) = self.last.get_mut(thing) else {
                continue;
            };
            let gone = !seen.beings.iter().any(|being| being.who.key == *key);
            // Someone who only was in a hit so far wasn't there before either.
            if gone && last.update.is_none() {
                continue;
            }
            if gone && !last.gone {
                // What they had is noted again when they come back.
                *last = Last::default();
            }
            if gone != last.gone {
                last.gone = gone;
                events.push(exists(*thing, !gone, at));
            }
        }
    }

    fn projectiles(
        &mut self,
        seen: &Seen,
        at: Ticks,
        events: &mut Vec<Timed>,
        rows: &mut Vec<Row>,
    ) {
        for projectile in &seen.projectiles {
            let owner = self.things.get(&projectile.owner).copied();
            let who = Who {
                key: projectile.key,
                model: projectile.id,
                param: 0,
            };
            let number = self.number(who, Kind::Projectile, owner, at, events);
            self.in_the_air.insert(projectile.key);
            let mut row = Row::new(number);
            for (field, value) in [Field::X, Field::Y, Field::Z]
                .into_iter()
                .zip(projectile.position)
            {
                row.set_f32(field, value);
            }
            rows.push(row);
        }
        if seen.more_projectiles {
            return;
        }
        let mut landed: Vec<u64> = self
            .in_the_air
            .iter()
            .copied()
            .filter(|key| !seen.projectiles.iter().any(|there| there.key == *key))
            .collect();
        landed.sort_unstable();
        for key in landed {
            self.in_the_air.remove(&key);
            // Another one can have the same key later.
            if let Some(number) = self.things.remove(&key) {
                events.push(exists(number, false, at));
            }
        }
    }
}

fn exists(thing: u32, there: bool, at: Ticks) -> Timed {
    Timed {
        at,
        event: Event::Changed {
            thing,
            value: Value::Exists,
            detail: 0,
            now: there.into(),
        },
    }
}

fn remember(hp: &mut VecDeque<(Ticks, i32)>, at: Ticks, now: i32) {
    if hp.len() == HP_KEPT {
        hp.pop_front();
    }
    hp.push_back((at, now));
}

/// How far away someone is, and where from the direction `from` faces, in
/// radians with the right side positive.
fn place(from: &Being, to: &Being) -> (f32, f32) {
    let [x, y, z] = [0, 1, 2].map(|i| to.position[i] - from.position[i]);
    let angle = f32::atan2(x, z) - from.facing;
    let turn = std::f32::consts::TAU;
    (
        (x * x + y * y + z * z).sqrt(),
        (angle + turn / 2.).rem_euclid(turn) - turn / 2.,
    )
}

impl Last {
    /// Notes the animations that began with this update.
    fn animate(&mut self, thing: u32, being: &Being, at: Ticks, events: &mut Vec<Timed>) {
        // Nothing was updated, for example while the game is paused.
        if self.update == Some(being.update) && self.playing == being.playing {
            return;
        }
        let mut before: Vec<Option<Playing>> = self.playing.drain(..).map(Some).collect();
        let main = self.main.take();
        let mut began = Vec::new();
        for (place, now) in being.playing.iter().enumerate() {
            // One that went back in time is the same animation once more.
            let goes_on = before
                .iter()
                .position(|known| known.is_some_and(|k| k.id == now.id && now.from >= k.to - 1e-3));
            match goes_on {
                Some(known) => {
                    before[known] = None;
                    if main == Some(known) {
                        self.main = Some(place);
                    }
                }
                None => began.push(place),
            }
        }
        if self.main.is_none() {
            // What played over the last one goes on alone when nothing follows.
            let alone = (!being.playing.is_empty()).then_some(0);
            self.main = began.first().copied().or(alone);
        }
        for place in began {
            let now = being.playing[place];
            events.push(Timed {
                at,
                event: Event::Animation {
                    thing,
                    id: now.id,
                    from: now.to,
                    length: now.length,
                    over: self.main != Some(place),
                },
            });
        }
        self.playing = being.playing.clone();
        self.update = Some(being.update);
    }

    /// Notes the values that differ from before. Those that are missing are 0.
    fn compare(
        &mut self,
        thing: u32,
        values: impl Iterator<Item = (Value, i64, i64)>,
        at: Ticks,
        events: &mut Vec<Timed>,
    ) {
        let mut note = |value, detail, now| {
            events.push(Timed {
                at,
                event: Event::Changed {
                    thing,
                    value,
                    detail,
                    now,
                },
            });
        };
        let mut missing: HashMap<(Value, i64), i64> = std::mem::take(&mut self.values);
        for (value, detail, now) in values {
            if missing.remove(&(value, detail)).unwrap_or(0) != now {
                note(value, detail, now);
            }
            if now != 0 {
                self.values.insert((value, detail), now);
            }
        }
        let mut missing: Vec<_> = missing.into_keys().collect();
        missing.sort_unstable_by_key(|&(value, detail)| (value as u8, detail));
        for (value, detail) in missing {
            note(value, detail, 0);
        }
    }
}

#[cfg(test)]
mod tests;
