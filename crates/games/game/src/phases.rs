//! The phases of bosses: which one a boss is in, and how to put it into another.
//!
//! What there is to know about a boss is a table in the crate of its game, and
//! this module works on it. A game brings along how to reach a character, see
//! [`Body`].
use {
    crate::effects::ActiveEffect,
    anyhow::{Context as _, bail, ensure},
    std::{
        convert::Infallible,
        fmt::Display,
        str::FromStr,
        time::{Duration, Instant},
    },
};

/// How long a boss has to begin an act it is made to do.
const ACT_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the game is asked while something is waited for.
const POLL: Duration = Duration::from_millis(50);
/// The most ways into one phase, one per body.
const WAYS: usize = 2;

/// How far health goes down. It never goes up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum To {
    /// Of the most it can have.
    Share(f32),
    Points(i32),
}

/// One thing to do on the way into a phase. All of them are done to the body
/// that is targeted, unless they name another one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Health(To),
    /// Takes the health lost this way from another body too, one that has the
    /// health of the whole fight.
    HealthWith(To, u32),
    AddEffect(u32),
    ClearEffect(u32),
    Play(u32),
    /// Keeps the boss from choosing the attack with this animation right after.
    CoolDown(u32),
    /// One of the numbers its battle script counts with.
    Number(u8, f32),
    /// Makes it do an act once, and waits until it began.
    Act(u8),
    /// Hits it with a bullet of this behavior from one of its own points.
    Bullet {
        point: i32,
        behavior: i32,
    },
    Wait(Duration),
    /// Does the steps to another body.
    At(u32, &'static [Step]),
    /// Makes another body the target.
    Aim(u32),
    IfFar {
        from: f32,
        then: &'static [Step],
        otherwise: &'static [Step],
    },
    /// Waits for an animation, then goes on with one or the other.
    IfPlays {
        animation: i32,
        within: Duration,
        then: &'static [Step],
        otherwise: &'static [Step],
    },
}

/// What tells that a phase is on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sign {
    Always,
    /// Any of these effects.
    Effects(&'static [u32]),
    /// At most this share of its health.
    Health(f32),
}

#[derive(Debug, Clone, Copy)]
pub struct Phase {
    pub name: &'static str,
    /// The bodies it is fought in, empty if that says nothing about it.
    bodies: &'static [u32],
    sign: Sign,
    ways: [Option<Way>; WAYS],
    form: bool,
    /// It only begins once you hit the boss.
    on_hit: bool,
    /// Nobody has seen this one work in the game yet.
    pub assumed: bool,
}

#[derive(Debug, Clone, Copy)]
struct Way {
    /// `None` works from every body.
    from: Option<u32>,
    steps: &'static [Step],
}

impl Phase {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            bodies: &[],
            sign: Sign::Always,
            ways: [None; WAYS],
            form: false,
            on_hit: false,
            assumed: false,
        }
    }

    pub const fn body(mut self, any: &'static [u32]) -> Self {
        self.bodies = any;
        self
    }

    pub const fn effects(mut self, any: &'static [u32]) -> Self {
        self.sign = Sign::Effects(any);
        self
    }

    pub const fn below(mut self, share: f32) -> Self {
        self.sign = Sign::Health(share);
        self
    }

    pub const fn by(self, steps: &'static [Step]) -> Self {
        self.way(None, steps)
    }

    /// How to get there from a certain body. Call it once per body.
    pub const fn from(self, body: u32, steps: &'static [Step]) -> Self {
        self.way(Some(body), steps)
    }

    const fn way(mut self, from: Option<u32>, steps: &'static [Step]) -> Self {
        let free = if self.ways[0].is_none() { 0 } else { 1 };
        self.ways[free] = Some(Way { from, steps });
        self
    }

    /// One of several forms it changes between, back and forth.
    pub const fn form(mut self) -> Self {
        self.form = true;
        self
    }

    /// The game waits for your next hit before it begins.
    pub const fn on_hit(mut self) -> Self {
        self.on_hit = true;
        self
    }

    pub const fn assumed(mut self) -> Self {
        self.assumed = true;
        self
    }

    fn steps(&self, from: u32) -> Option<&'static [Step]> {
        (self.ways.iter().flatten())
            .find(|way| way.from.is_none_or(|body| body == from))
            .map(|way| way.steps)
    }

    fn is_on(&self, seen: &Seen) -> bool {
        (self.bodies.is_empty() || self.bodies.contains(&seen.body))
            && match self.sign {
                Sign::Always => true,
                Sign::Effects(any) => any.iter().any(|id| seen.effects.contains(id)),
                Sign::Health(share) => seen.health <= share,
            }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Boss {
    /// What the game calls its bodies.
    pub bodies: &'static [u32],
    /// In the order they are fought.
    pub phases: &'static [Phase],
}

/// What a body looks like right now.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub body: u32,
    /// Its share of the most health.
    pub health: f32,
    pub effects: Vec<u32>,
}

/// One phase of the target, for the list to pick from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub name: &'static str,
    /// Whether it is in this phase now.
    pub now: bool,
    pub can_force: bool,
    /// Whether it only begins once you hit the boss.
    pub on_hit: bool,
    pub assumed: bool,
}

impl Boss {
    pub fn find(bosses: &'static [Boss], body: u32) -> Option<&'static Boss> {
        bosses.iter().find(|boss| boss.bodies.contains(&body))
    }

    /// The place of the phase that it is in.
    pub fn now(&self, seen: &Seen) -> usize {
        (self.phases.iter())
            .rposition(|phase| phase.is_on(seen))
            .unwrap_or_default()
    }

    /// The effects that mark its phases.
    pub fn effects(&self) -> impl Iterator<Item = u32> + use<> {
        let all = self.phases.iter().flat_map(|phase| match phase.sign {
            Sign::Effects(any) => any,
            Sign::Always | Sign::Health(_) => &[],
        });
        all.copied()
    }

    fn can_force(&self, seen: &Seen, wanted: usize) -> bool {
        if seen.health <= 0. {
            return false;
        }
        let now = self.now(seen);
        let forms = self.phases[now].form && self.phases[wanted].form;
        self.phases[wanted].steps(seen.body).is_some() && (wanted > now || (forms && wanted != now))
    }

    pub fn choices(&self, seen: &Seen) -> Vec<Choice> {
        let now = self.now(seen);
        (self.phases.iter().enumerate())
            .map(|(index, phase)| Choice {
                name: phase.name,
                now: index == now,
                can_force: self.can_force(seen, index),
                on_hit: phase.on_hit,
                assumed: phase.assumed,
            })
            .collect()
    }
}

/// The phases of a body, none if it isn't a boss that has some.
pub fn choices(bosses: &'static [Boss], body: &mut impl Body) -> anyhow::Result<Vec<Choice>> {
    let Some(boss) = Boss::find(bosses, body.id()?) else {
        return Ok(Vec::new());
    };
    Ok(boss.choices(&body.see()?))
}

/// A phase as the user calls it: its name, or only the number in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhaseName(String);

impl PhaseName {
    fn means(&self, name: &str) -> bool {
        let number = name.strip_prefix("Phase ");
        self.0.eq_ignore_ascii_case(name) || number == Some(&self.0)
    }
}

impl FromStr for PhaseName {
    type Err = Infallible;

    fn from_str(name: &str) -> Result<Self, Infallible> {
        Ok(Self(name.trim().to_owned()))
    }
}

impl Display for PhaseName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// A character in a running game. What a game can't do, no table of it asks for.
pub trait Body: Sized {
    fn id(&mut self) -> anyhow::Result<u32>;
    /// Another character, found by its [`id`](Self::id).
    fn other(&mut self, id: u32) -> anyhow::Result<Self>;
    /// What it has now and the most it can have.
    fn health(&mut self) -> anyhow::Result<(i32, i32)>;
    fn set_health(&mut self, health: i32) -> anyhow::Result<()>;
    fn effects(&mut self) -> anyhow::Result<Vec<ActiveEffect>>;

    fn add_effect(&mut self, _id: u32) -> anyhow::Result<()> {
        unsupported()
    }
    fn clear_effect(&mut self, _id: u32) -> anyhow::Result<()> {
        unsupported()
    }
    fn play(&mut self, _animation: u32) -> anyhow::Result<()> {
        unsupported()
    }
    fn cool_down(&mut self, _animation: u32) -> anyhow::Result<()> {
        unsupported()
    }
    fn set_number(&mut self, _index: u8, _value: f32) -> anyhow::Result<()> {
        unsupported()
    }
    fn shoot(&mut self, _point: i32, _behavior: i32) -> anyhow::Result<()> {
        unsupported()
    }
    fn aim(&mut self) -> anyhow::Result<()> {
        unsupported()
    }
    fn animation(&mut self) -> anyhow::Result<i32> {
        unsupported()
    }
    /// How far away you are.
    fn distance(&mut self) -> anyhow::Result<f32> {
        unsupported()
    }
    fn last_act(&mut self) -> anyhow::Result<u8> {
        unsupported()
    }
    fn set_last_act(&mut self, _act: u8) -> anyhow::Result<()> {
        unsupported()
    }
    /// 0 lets it choose by itself again.
    fn repeat_act(&mut self, _act: u8) -> anyhow::Result<()> {
        unsupported()
    }

    fn wait(&mut self, time: Duration) {
        std::thread::sleep(time);
    }

    fn see(&mut self) -> anyhow::Result<Seen> {
        let (health, max) = self.health()?;
        ensure!(max > 0, "This character has no health");
        Ok(Seen {
            body: self.id()?,
            health: health as f32 / max as f32,
            effects: self.effects()?.iter().map(|effect| effect.id).collect(),
        })
    }
}

fn unsupported<T>() -> anyhow::Result<T> {
    bail!("This can't be done in this game")
}

/// Makes the AI do `act` once: asks for it until the AI says it began, which
/// has to be within 5 s. It chooses by itself again however the wait ends.
pub fn force_act(body: &mut impl Body, act: u8) -> anyhow::Result<()> {
    if body.last_act()? == act {
        // Or the one it did before would count as the one it is made to do.
        body.set_last_act(0)?;
    }
    body.repeat_act(act)?;
    let began = until(body, ACT_TIMEOUT, |body| Ok(body.last_act()? == act));
    let cleared = body.repeat_act(0);
    let began = began?;
    cleared?;
    ensure!(began, "The enemy didn't start act {act} within 5 s");
    Ok(())
}

/// Whether something came true in time.
fn until<B: Body>(
    body: &mut B,
    within: Duration,
    mut is: impl FnMut(&mut B) -> anyhow::Result<bool>,
) -> anyhow::Result<bool> {
    let start = Instant::now();
    let mut waited = Duration::ZERO;
    loop {
        if is(body)? {
            return Ok(true);
        }
        if waited.max(start.elapsed()) >= within {
            return Ok(false);
        }
        body.wait(POLL);
        waited += POLL;
    }
}

/// Takes health down to `to` and tells how much that was.
fn lower(body: &mut impl Body, to: To) -> anyhow::Result<i32> {
    let (health, max) = body.health()?;
    let wanted = match to {
        To::Share(share) => crate::health::from_percent(share * 100., max)?,
        To::Points(points) => points,
    };
    if wanted >= health {
        return Ok(0);
    }
    body.set_health(wanted)?;
    Ok(health - wanted)
}

fn follow(body: &mut impl Body, steps: &[Step]) -> anyhow::Result<()> {
    for step in steps {
        match *step {
            Step::Health(to) => {
                lower(body, to)?;
            }
            Step::HealthWith(to, whole) => {
                // Looked up first, or only half of it would happen.
                let mut whole = body.other(whole)?;
                let lost = lower(body, to)?;
                let (health, _) = whole.health()?;
                whole.set_health((health - lost).max(1))?;
            }
            Step::AddEffect(id) => body.add_effect(id)?,
            Step::ClearEffect(id) => body.clear_effect(id)?,
            Step::Play(animation) => body.play(animation)?,
            Step::CoolDown(animation) => body.cool_down(animation)?,
            Step::Number(index, value) => body.set_number(index, value)?,
            Step::Act(act) => force_act(body, act)?,
            Step::Bullet { point, behavior } => body.shoot(point, behavior)?,
            Step::Wait(time) => body.wait(time),
            Step::At(id, steps) => follow(&mut body.other(id)?, steps)?,
            Step::Aim(id) => body.other(id)?.aim()?,
            Step::IfFar {
                from,
                then,
                otherwise,
            } => {
                let far = body.distance()? >= from;
                follow(body, if far { then } else { otherwise })?;
            }
            Step::IfPlays {
                animation,
                within,
                then,
                otherwise,
            } => {
                let plays = until(body, within, |body| Ok(body.animation()? == animation))?;
                follow(body, if plays { then } else { otherwise })?;
            }
        }
    }
    Ok(())
}

const NO_PHASES: &str = "This target has no phases to choose from";

/// Puts the target into the phase with this name.
pub fn force(
    bosses: &'static [Boss],
    body: &mut impl Body,
    name: &PhaseName,
) -> anyhow::Result<()> {
    let seen = body.see()?;
    let boss = Boss::find(bosses, seen.body).context(NO_PHASES)?;
    let wanted = (boss.phases.iter())
        .position(|phase| name.means(phase.name))
        .with_context(|| {
            let names: Vec<_> = boss.phases.iter().map(|phase| phase.name).collect();
            format!("There is no {name}, only {}", names.join(", "))
        })?;
    enter(boss, body, &seen, wanted)
}

/// Puts the target into the next phase it can be forced into.
pub fn next(bosses: &'static [Boss], body: &mut impl Body) -> anyhow::Result<()> {
    let seen = body.see()?;
    let boss = Boss::find(bosses, seen.body).context(NO_PHASES)?;
    let after = boss.now(&seen) + 1;
    let wanted = (after..boss.phases.len())
        .find(|&index| boss.can_force(&seen, index))
        .context("This is its last phase")?;
    enter(boss, body, &seen, wanted)
}

fn enter(boss: &Boss, body: &mut impl Body, seen: &Seen, wanted: usize) -> anyhow::Result<()> {
    ensure!(seen.health > 0., "The target is dead");
    let phase = &boss.phases[wanted];
    let steps = phase
        .steps(seen.body)
        .filter(|_| boss.can_force(seen, wanted))
        .with_context(|| {
            let now = boss.phases[boss.now(seen)].name;
            format!("{} can't follow {now}", phase.name)
        })?;
    follow(body, steps)
}

/// What is wrong with a table, for the tests of the games.
pub fn mistakes(bosses: &[Boss]) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut known = Vec::new();
    for boss in bosses {
        let bodies = boss.bodies;
        let mut say = |what: String| wrong.push(format!("{bodies:?}: {what}"));
        for body in bodies {
            if known.contains(body) {
                say(format!("{body} is listed twice"));
            }
            known.push(*body);
        }
        if boss.phases.len() < 2 {
            say("has nothing to choose from".into());
        }
        for (index, phase) in boss.phases.iter().enumerate() {
            let name = phase.name;
            if boss.phases[..index].iter().any(|other| other.name == name) {
                say(format!("{name} is listed twice"));
            }
            if index > 0 && phase.ways[0].is_none() {
                say(format!("no way into {name}"));
            }
            let from = phase.ways.iter().flatten().filter_map(|way| way.from);
            for body in phase.bodies.iter().copied().chain(from) {
                if !bodies.contains(&body) {
                    say(format!("{name} is about {body}, which isn't one of them"));
                }
            }
            if let Sign::Health(share) = phase.sign
                && !(0.0..1.0).contains(&share)
            {
                say(format!("{name} begins at {share}"));
            }
            for way in phase.ways.iter().flatten() {
                bad_steps(way.steps, &mut |what| say(format!("{name}: {what}")));
            }
        }
    }
    wrong
}

fn bad_steps(steps: &[Step], say: &mut dyn FnMut(String)) {
    if steps.is_empty() {
        say("does nothing".into());
    }
    for step in steps {
        match step {
            Step::Health(To::Share(share)) | Step::HealthWith(To::Share(share), _)
                if !(0.0..1.0).contains(share) =>
            {
                say(format!("{step:?}"));
            }
            Step::At(_, steps) => bad_steps(steps, say),
            Step::IfFar {
                then, otherwise, ..
            }
            | Step::IfPlays {
                then, otherwise, ..
            } => {
                bad_steps(then, say);
                bad_steps(otherwise, say);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        std::{cell::RefCell, collections::BTreeMap, rc::Rc},
    };

    const FIRST: u32 = 801;
    const SECOND: u32 = 800;

    static BOSSES: &[Boss] = &[
        // Changes at 60 %, and again at 30 % with an act.
        Boss {
            bodies: &[1],
            phases: &[
                Phase::new("Phase 1"),
                Phase::new("Phase 2").effects(&[20, 30]).by(&[
                    Step::Health(To::Share(0.6)),
                    Step::AddEffect(20),
                    Step::Play(3026),
                ]),
                Phase::new("Phase 2.5")
                    .effects(&[30])
                    .by(&[Step::Health(To::Share(0.3)), Step::Act(13)]),
            ],
        },
        // Two bodies, and the second has the health of both.
        Boss {
            bodies: &[FIRST, SECOND],
            phases: &[
                Phase::new("Phase 1").body(&[FIRST]),
                Phase::new("Phase 2").body(&[SECOND]).from(
                    FIRST,
                    &[Step::HealthWith(To::Points(1), SECOND), Step::Aim(SECOND)],
                ),
                Phase::new("Phase 3")
                    .body(&[SECOND])
                    .below(0.25)
                    .from(SECOND, &[Step::Health(To::Share(0.25))]),
            ],
        },
        // Forms it goes back and forth between, and a last phase.
        Boss {
            bodies: &[2],
            phases: &[
                Phase::new("Sword").form().by(&[Step::Play(20000)]),
                Phase::new("Lance")
                    .form()
                    .effects(&[5404])
                    .by(&[Step::Play(20001)]),
                Phase::new("Gwyn")
                    .effects(&[5408])
                    .by(&[Step::Health(To::Share(0.05))]),
            ],
        },
    ];

    #[derive(Default, Clone)]
    struct Chr {
        health: i32,
        max: i32,
        effects: Vec<u32>,
        last_act: u8,
        repeats: u8,
        /// Whether its AI does what it is told.
        asleep: bool,
    }

    #[derive(Clone)]
    struct Fake {
        id: u32,
        world: Rc<RefCell<BTreeMap<u32, Chr>>>,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Fake {
        fn new(id: u32, health: i32, max: i32) -> Self {
            let chr = Chr {
                health,
                max,
                ..Chr::default()
            };
            Self {
                id,
                world: Rc::new(RefCell::new(BTreeMap::from([(id, chr)]))),
                log: Rc::default(),
            }
        }

        fn and(self, id: u32, health: i32, max: i32) -> Self {
            let chr = Chr {
                health,
                max,
                ..Chr::default()
            };
            self.world.borrow_mut().insert(id, chr);
            self
        }

        fn with(self, change: impl FnOnce(&mut Chr)) -> Self {
            self.chr(change);
            self
        }

        fn chr<T>(&self, look: impl FnOnce(&mut Chr) -> T) -> T {
            look(self.world.borrow_mut().get_mut(&self.id).unwrap())
        }

        fn note(&self, what: String) -> anyhow::Result<()> {
            self.log.borrow_mut().push(what);
            Ok(())
        }
    }

    impl Body for Fake {
        fn id(&mut self) -> anyhow::Result<u32> {
            Ok(self.id)
        }
        fn other(&mut self, id: u32) -> anyhow::Result<Self> {
            ensure!(self.world.borrow().contains_key(&id), "{id} isn't there");
            Ok(Self { id, ..self.clone() })
        }
        fn health(&mut self) -> anyhow::Result<(i32, i32)> {
            Ok(self.chr(|chr| (chr.health, chr.max)))
        }
        fn set_health(&mut self, health: i32) -> anyhow::Result<()> {
            self.chr(|chr| chr.health = health);
            Ok(())
        }
        fn effects(&mut self) -> anyhow::Result<Vec<ActiveEffect>> {
            let effect = |id: &u32| ActiveEffect {
                id: *id,
                time_left: 0.,
                duration: 0.,
            };
            Ok(self.chr(|chr| chr.effects.iter().map(effect).collect()))
        }
        fn add_effect(&mut self, id: u32) -> anyhow::Result<()> {
            self.chr(|chr| chr.effects.push(id));
            Ok(())
        }
        fn play(&mut self, animation: u32) -> anyhow::Result<()> {
            self.note(format!("play {animation}"))
        }
        fn aim(&mut self) -> anyhow::Result<()> {
            self.note(format!("aim {}", self.id))
        }
        fn last_act(&mut self) -> anyhow::Result<u8> {
            Ok(self.chr(|chr| chr.last_act))
        }
        fn set_last_act(&mut self, act: u8) -> anyhow::Result<()> {
            self.chr(|chr| chr.last_act = act);
            Ok(())
        }
        fn repeat_act(&mut self, act: u8) -> anyhow::Result<()> {
            self.chr(|chr| chr.repeats = act);
            self.note(format!("repeat {act}"))
        }
        fn wait(&mut self, _: Duration) {
            self.chr(|chr| {
                if !chr.asleep {
                    chr.last_act = chr.repeats;
                }
            });
        }
    }

    fn named(name: &str) -> PhaseName {
        name.parse().unwrap()
    }

    fn forced(fake: &mut Fake) -> Vec<&'static str> {
        choices(BOSSES, fake)
            .unwrap()
            .iter()
            .filter(|choice| choice.can_force)
            .map(|choice| choice.name)
            .collect()
    }

    fn now(fake: &mut Fake) -> &'static str {
        let choices = choices(BOSSES, fake).unwrap();
        let mut now = choices.iter().filter(|choice| choice.now);
        let name = now.next().unwrap().name;
        assert_eq!(now.next(), None);
        name
    }

    #[test]
    fn the_tables_here_are_right() {
        assert_eq!(mistakes(BOSSES), Vec::<String>::new());
    }

    #[test]
    fn a_table_with_mistakes_is_found_out() {
        static WRONG: &[Boss] = &[Boss {
            bodies: &[1, 1],
            phases: &[
                Phase::new("Phase 1"),
                Phase::new("Phase 1").body(&[3]).by(&[]),
                Phase::new("Phase 2").below(60.),
                Phase::new("Phase 3").by(&[Step::Health(To::Share(60.))]),
            ],
        }];
        assert_eq!(mistakes(WRONG).len(), 7, "{:#?}", mistakes(WRONG));
    }

    #[test]
    fn only_bosses_with_phases_have_a_list() {
        assert_eq!(choices(BOSSES, &mut Fake::new(7, 100, 100)).unwrap(), []);
        let error = next(BOSSES, &mut Fake::new(7, 100, 100)).unwrap_err();
        assert_eq!(error.to_string(), NO_PHASES);
    }

    #[test]
    fn a_dead_boss_has_nothing_to_choose() {
        assert_eq!(forced(&mut Fake::new(1, 0, 1000)), Vec::<&str>::new());
    }

    #[test]
    fn effects_tell_the_phase() {
        let mut boss = Fake::new(1, 1000, 1000);
        assert_eq!(now(&mut boss), "Phase 1");
        assert_eq!(forced(&mut boss), ["Phase 2", "Phase 2.5"]);
        let mut boss = boss.with(|chr| chr.effects = vec![7, 20]);
        assert_eq!(now(&mut boss), "Phase 2");
        assert_eq!(forced(&mut boss), ["Phase 2.5"]);
        let mut boss = boss.with(|chr| chr.effects = vec![30]);
        assert_eq!(now(&mut boss), "Phase 2.5");
        assert_eq!(forced(&mut boss), Vec::<&str>::new());
        assert!(next(BOSSES, &mut boss).is_err());
    }

    #[test]
    fn next_goes_through_the_phases() {
        let mut boss = Fake::new(1, 1000, 1000);
        next(BOSSES, &mut boss).unwrap();
        assert_eq!(boss.health().unwrap(), (600, 1000));
        assert_eq!(*boss.log.borrow(), ["play 3026"]);
        assert_eq!(now(&mut boss), "Phase 2");
        next(BOSSES, &mut boss).unwrap();
        assert_eq!(boss.health().unwrap(), (300, 1000));
        assert_eq!(boss.chr(|chr| (chr.last_act, chr.repeats)), (13, 0));
    }

    #[test]
    fn health_never_goes_up() {
        let mut boss = Fake::new(1, 200, 1000);
        force(BOSSES, &mut boss, &named("Phase 2")).unwrap();
        assert_eq!(boss.health().unwrap(), (200, 1000));
    }

    #[test]
    fn a_phase_goes_by_its_name_or_number() {
        for name in ["Phase 2.5", " phase 2.5 ", "2.5"] {
            let mut boss = Fake::new(1, 1000, 1000);
            force(BOSSES, &mut boss, &named(name)).unwrap();
            assert_eq!(boss.health().unwrap(), (300, 1000), "{name}");
        }
        let mut boss = Fake::new(1, 1000, 1000);
        let error = force(BOSSES, &mut boss, &named("3")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "There is no 3, only Phase 1, Phase 2, Phase 2.5"
        );
        assert!(force(BOSSES, &mut boss, &named("Phase 1")).is_err());
        assert_eq!(boss.health().unwrap(), (1000, 1000));
    }

    #[test]
    fn the_same_act_has_to_begin_once_more() {
        let mut boss = Fake::new(1, 1000, 1000).with(|chr| chr.last_act = 13);
        force_act(&mut boss, 13).unwrap();
        assert_eq!(*boss.log.borrow(), ["repeat 13", "repeat 0"]);
    }

    #[test]
    fn an_act_that_never_begins_is_given_up() {
        let mut boss = Fake::new(1, 1000, 1000).with(|chr| chr.asleep = true);
        assert!(force_act(&mut boss, 13).is_err());
        assert_eq!(boss.chr(|chr| chr.repeats), 0);
    }

    #[test]
    fn the_second_body_loses_the_same_health() {
        let mut boss = Fake::new(FIRST, 900, 1000).and(SECOND, 2900, 3000);
        assert_eq!(now(&mut boss), "Phase 1");
        assert_eq!(forced(&mut boss), ["Phase 2"]);
        next(BOSSES, &mut boss).unwrap();
        assert_eq!(boss.health().unwrap(), (1, 1000));
        let mut second = boss.other(SECOND).unwrap();
        assert_eq!(second.health().unwrap(), (2001, 3000));
        assert_eq!(*boss.log.borrow(), ["aim 800"]);
        assert_eq!(now(&mut second), "Phase 2");
        assert_eq!(forced(&mut second), ["Phase 3"]);
    }

    #[test]
    fn nothing_happens_without_the_second_body() {
        let mut boss = Fake::new(FIRST, 900, 1000);
        assert!(next(BOSSES, &mut boss).is_err());
        assert_eq!(boss.health().unwrap(), (900, 1000));
    }

    #[test]
    fn forms_go_back_and_forth_until_the_last_phase() {
        let mut boss = Fake::new(2, 1000, 1000);
        assert_eq!(now(&mut boss), "Sword");
        assert_eq!(forced(&mut boss), ["Lance", "Gwyn"]);
        let mut boss = boss.with(|chr| chr.effects = vec![5404]);
        assert_eq!(forced(&mut boss), ["Sword", "Gwyn"]);
        force(BOSSES, &mut boss, &named("sword")).unwrap();
        assert_eq!(*boss.log.borrow(), ["play 20000"]);
        let mut boss = boss.with(|chr| chr.effects = vec![5408]);
        assert_eq!(now(&mut boss), "Gwyn");
        assert_eq!(forced(&mut boss), Vec::<&str>::new());
    }

    #[test]
    fn a_dead_boss_stays_dead() {
        let mut boss = Fake::new(1, 0, 1000);
        assert!(next(BOSSES, &mut boss).is_err());
        assert_eq!(boss.chr(|chr| chr.effects.len()), 0);
    }
}
