//! The order in which a phase's questions are asked: side first or distance
//! first, whichever needs fewer rows. A boss that picks the same in front of
//! it and to its sides beyond 5 m gets one row for that, not three.
use super::sweep::{Picks, close, percent};
use super::{ComboSide, Phase, Range, Side, Tree};
use crate::{Outcome, Step};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A place around the boss, as asked about in one question.
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    Side(Side),
    Distance { from: f32, to: Option<f32> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// What it picks from there.
    Pick(Range),
    /// The answers to one question, in reading order.
    Ask(Vec<(Place, Plan)>),
}

/// What can follow some attacks, told like a phase.
#[derive(Clone, Debug, PartialEq)]
pub struct Follow {
    /// The attacks it follows, which all go on the same way.
    pub after: Vec<u32>,
    /// In which of the tree's states.
    pub states: Vec<usize>,
    /// Its acts are indices into `chains`.
    pub plan: Plan,
    pub chains: Vec<Vec<Step>>,
}

impl Plan {
    /// Without the places where nothing follows. `None` when that is all.
    fn without_nothing(self) -> Option<Self> {
        match self {
            Self::Pick(range) => (!range.acts.is_empty()).then_some(Self::Pick(range)),
            Self::Ask(answers) => {
                let answers: Vec<(Place, Self)> = (answers.into_iter())
                    .filter_map(|(place, plan)| Some((place, plan.without_nothing()?)))
                    .collect();
                (!answers.is_empty()).then_some(Self::Ask(answers))
            }
        }
    }
}

/// What an outcome does that can be seen, and ends in no new pick.
fn seen(outcome: &Outcome) -> Vec<Step> {
    (outcome.steps.iter())
        .filter(|step| !step.is_bookkeeping() && !matches!(step, Step::Replan))
        .cloned()
        .collect()
}

/// A plan whose acts are indices into the chains next to it.
type Told = (Plan, Vec<Vec<Step>>);

/// The follow-ups of one effect as a plan over the chains they are.
fn follow_plan(sides: &[ComboSide]) -> Option<Told> {
    let mut chains: Vec<Vec<Step>> = Vec::new();
    let sides = (sides.iter())
        .map(|side| Side {
            spans: side.spans.clone(),
            ranges: (side.ranges.iter())
                .map(|range| {
                    let mut acts: Vec<(u32, f64)> = Vec::new();
                    let mut none = 0.;
                    for outcome in &range.outcomes {
                        let steps = seen(outcome);
                        if steps.is_empty() {
                            none += outcome.chance;
                            continue;
                        }
                        let index = chains.iter().position(|chain| *chain == steps);
                        let index = index.unwrap_or_else(|| {
                            chains.push(steps);
                            chains.len() - 1
                        }) as u32;
                        match acts.iter_mut().find(|(act, _)| *act == index) {
                            Some((_, chance)) => *chance += outcome.chance,
                            None => acts.push((index, outcome.chance)),
                        }
                    }
                    acts.sort_by(|a, b| b.1.total_cmp(&a.1));
                    Range {
                        from: range.from,
                        to: range.to,
                        acts,
                        none,
                        idle: None,
                    }
                })
                .collect(),
        })
        .collect();
    let phase = Phase {
        hp_from: 0.,
        hp_to: 1.,
        first: Vec::new(),
        sides,
    };
    Some((phase.plan().without_nothing()?, chains))
}

impl Tree {
    /// What can follow each attack it can get to with `hp` left, 0–1, the
    /// ones it picks first. Attacks that go on alike are told once.
    pub fn follows(&self, hp: f32) -> Vec<Follow> {
        let mut plans: BTreeMap<*const ComboSide, Option<Told>> = BTreeMap::new();
        let mut out: Vec<(*const ComboSide, Follow)> = Vec::new();
        let picked = self.acts.values().flat_map(|act| &act.plan);
        let mut queue: std::collections::VecDeque<u32> = picked
            .flat_map(|outcome| &outcome.steps)
            .filter_map(Step::animation)
            .collect();
        let mut done = BTreeSet::new();
        while let Some(attack) = queue.pop_front() {
            if !done.insert(attack) {
                continue;
            }
            for follow in self.follow_ups(&self.started_by(&[attack]), hp) {
                let id = follow.sides.as_ptr();
                let plan = plans.entry(id).or_insert_with(|| follow_plan(follow.sides));
                let Some((plan, chains)) = plan else {
                    continue;
                };
                let steps = chains.iter().flatten();
                queue.extend(steps.filter_map(Step::animation));
                let same =
                    |(other, told): &&mut (_, Follow)| *other == id && told.states == follow.states;
                match out.iter_mut().find(same) {
                    Some((_, told)) => told.after.push(attack),
                    None => out.push((
                        id,
                        Follow {
                            after: vec![attack],
                            states: follow.states.clone(),
                            plan: plan.clone(),
                            chains: chains.clone(),
                        },
                    )),
                }
            }
        }
        out.into_iter().map(|(_, follow)| follow).collect()
    }
}

/// More sides than this are asked about one by one.
const MAX_SIDES: usize = 7;
/// What another question costs, in rows: less than one, so it only decides
/// between plans of the same length.
const QUESTION: f32 = 0.1;
/// More questions than this after the first one are hard to follow. Side and
/// distance, each asked once, can always tell everything apart.
const FURTHER: u8 = 1;

/// Some of the sides, as bits, and distances `from..to`, as cut indices.
type Region = (u32, usize, usize);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Question {
    Side,
    Distance,
}

#[derive(Clone, Copy)]
enum Split {
    Sides(u32),
    Distance(usize),
}

/// What is asked about a region, and how many other questions may follow.
type Asked = (Region, Question, u8);

struct Grid<'a> {
    sides: &'a [Side],
    cuts: Vec<f32>,
    /// What each side picks between two cuts: the same number, the same pick.
    cells: Vec<Vec<usize>>,
    best: HashMap<Asked, (f32, Option<Split>)>,
}

impl Phase {
    /// The phase's sides and distances in the order that is shortest to read.
    pub fn plan(&self) -> Plan {
        let sides: Vec<Side> = (self.sides.iter())
            .filter(|side| !side.ranges.is_empty())
            .cloned()
            .collect();
        if sides.is_empty() {
            return Plan::Ask(Vec::new());
        }
        if sides.len() > MAX_SIDES {
            return Plan::Ask(
                sides
                    .iter()
                    .map(|side| (whole(side), alone(side)))
                    .collect(),
            );
        }
        let mut grid = Grid::new(&sides);
        let all = ((1 << sides.len()) - 1, 0, grid.cuts.len());
        grid.plan(all, FURTHER)
    }
}

fn whole(side: &Side) -> Place {
    Place::Side(Side {
        spans: side.spans.clone(),
        ranges: Vec::new(),
    })
}

/// One side by its distances.
fn alone(side: &Side) -> Plan {
    match side.ranges.as_slice() {
        [range] => Plan::Pick(range.clone()),
        ranges => Plan::Ask(
            ranges
                .iter()
                .map(|range| {
                    let (from, to) = (range.from, range.to);
                    (Place::Distance { from, to }, Plan::Pick(range.clone()))
                })
                .collect(),
        ),
    }
}

fn picks(range: &Range) -> Picks {
    range
        .acts
        .iter()
        .map(|(act, chance)| (*act, percent(*chance)))
        .collect()
}

impl<'a> Grid<'a> {
    fn new(sides: &'a [Side]) -> Self {
        let mut cuts: Vec<f32> = (sides.iter())
            .flat_map(|side| side.ranges.iter().map(|range| range.from))
            .collect();
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        let mut known: Vec<Picks> = Vec::new();
        let cells = (sides.iter())
            .map(|side| {
                (cuts.iter())
                    .map(|cut| {
                        let range = side.ranges.iter().find(|range| range.contains(*cut));
                        let picks = range.map(picks).unwrap_or_default();
                        let same = known.iter().position(|other| close(other, &picks));
                        same.unwrap_or_else(|| {
                            known.push(picks);
                            known.len() - 1
                        })
                    })
                    .collect()
            })
            .collect();
        Self {
            sides,
            cuts,
            cells,
            best: HashMap::new(),
        }
    }

    fn members(&self, sides: u32) -> impl Iterator<Item = usize> + use<> {
        (0..self.sides.len()).filter(move |side| sides & (1 << side) != 0)
    }

    fn is_one_pick(&self, (sides, from, to): Region) -> bool {
        let mut cells = self
            .members(sides)
            .flat_map(|side| &self.cells[side][from..to]);
        let first = cells.next();
        cells.all(|cell| Some(cell) == first)
    }

    /// Rows a region takes under a question of the kind `above`.
    fn cost(&mut self, region: Region, above: Question, further: u8) -> f32 {
        if self.is_one_pick(region) {
            return 1.;
        }
        let mut cost = |question| {
            // Answers to the same kind of question join the one above.
            if question == above {
                self.solve(region, question, further)
            } else if further > 0 {
                self.solve(region, question, further - 1) + QUESTION
            } else {
                f32::INFINITY
            }
        };
        cost(Question::Side).min(cost(Question::Distance))
    }

    /// The fewest rows when `question` is asked first.
    fn solve(&mut self, region: Region, question: Question, further: u8) -> f32 {
        if let Some((cost, _)) = self.best.get(&(region, question, further)) {
            return *cost;
        }
        let (sides, from, to) = region;
        let mut best = (f32::INFINITY, None);
        let mut consider = |cost: f32, split| {
            if cost + 1e-3 < best.0 {
                best = (cost, Some(split));
            }
        };
        match question {
            Question::Distance => {
                for cut in from + 1..to {
                    let near = self.cost((sides, from, cut), question, further);
                    let far = self.cost((sides, cut, to), question, further);
                    consider(near + far, Split::Distance(cut));
                }
            }
            Question::Side => {
                // The lowest side stays in the first half, so that no split
                // is tried twice.
                let lowest = sides.isolate_lowest_one();
                let mut part = (sides - 1) & sides;
                while part > 0 {
                    if part & lowest != 0 {
                        let rest = sides & !part;
                        // Sides next to each other read better together.
                        let apart = self.spans(part).len() + self.spans(rest).len();
                        let cost = self.cost((part, from, to), question, further)
                            + self.cost((rest, from, to), question, further)
                            + 0.01 * apart as f32;
                        consider(cost, Split::Sides(part));
                    }
                    part = (part - 1) & sides;
                }
            }
        }
        self.best.insert((region, question, further), best);
        best.0
    }

    /// The angles of some sides, joined where they touch.
    fn spans(&self, sides: u32) -> Vec<(f32, f32)> {
        let mut spans: Vec<(f32, f32)> = (self.members(sides))
            .flat_map(|side| self.sides[side].spans.iter().copied())
            .collect();
        let touch = |a: f32, b: f32| (a - b).rem_euclid(360.).min((b - a).rem_euclid(360.)) < 0.5;
        while let Some((i, j)) = (0..spans.len())
            .flat_map(|i| (0..spans.len()).map(move |j| (i, j)))
            .find(|(i, j)| i != j && touch(spans[*i].1, spans[*j].0))
        {
            let length = |(from, to): (f32, f32)| match (to - from).rem_euclid(360.) {
                0. => 360.,
                length => length,
            };
            let (first, next) = (spans[i], spans[j]);
            spans[i] = (first.0, first.0 + length(first) + length(next));
            spans.remove(j);
        }
        spans
    }

    fn plan(&mut self, region: Region, further: u8) -> Plan {
        let (sides, from, to) = region;
        if self.is_one_pick(region) {
            let side = self.members(sides).next().unwrap_or_default();
            let cut = self.cuts[from];
            let ranges = &self.sides[side].ranges;
            let range = ranges.iter().find(|range| range.contains(cut));
            let (acts, none) = range.map_or((Vec::new(), 1.), |r| (r.acts.clone(), r.none));
            return Plan::Pick(Range {
                from: cut,
                to: self.cuts.get(to).copied(),
                acts,
                none,
                idle: range.and_then(|range| range.idle),
            });
        }
        let by_side = self.solve(region, Question::Side, further);
        let by_distance = self.solve(region, Question::Distance, further);
        let question = if by_side <= by_distance {
            Question::Side
        } else {
            Question::Distance
        };
        let mut answers = Vec::new();
        self.answers((region, question, further), &mut answers);
        // The front first, then around clockwise.
        answers.sort_by_key(|(place, _)| match place {
            Place::Side(side) => side.spans.first().map_or(0, |(from, to)| {
                let middle = from + (to - from).rem_euclid(360.) / 2.;
                ((middle + 45.).rem_euclid(360.) * 10.) as i32
            }),
            Place::Distance { from, .. } => (from * 100.) as i32,
        });
        Plan::Ask(answers)
    }

    /// The answers to one question, however many splits it takes.
    fn answers(&mut self, asked: Asked, out: &mut Vec<(Place, Plan)>) {
        let (region, question, further) = asked;
        let (sides, from, to) = region;
        let own = if self.is_one_pick(region) {
            None
        } else {
            let cost = self.solve(region, question, further);
            // Another question first can be shorter.
            (cost <= self.cost(region, question, further)).then_some(())
        };
        let split = own.and_then(|()| self.best.get(&asked)?.1);
        match split {
            Some(Split::Distance(cut)) => {
                self.answers(((sides, from, cut), question, further), out);
                self.answers(((sides, cut, to), question, further), out);
            }
            Some(Split::Sides(part)) => {
                self.answers(((part, from, to), question, further), out);
                self.answers(((sides & !part, from, to), question, further), out);
            }
            None => {
                let place = match question {
                    Question::Side => Place::Side(Side {
                        spans: self.spans(sides),
                        ranges: Vec::new(),
                    }),
                    Question::Distance => Place::Distance {
                        from: self.cuts[from],
                        to: self.cuts.get(to).copied(),
                    },
                };
                let plan = self.plan(region, further.saturating_sub(1));
                out.push((place, plan));
            }
        }
    }
}

#[cfg(test)]
mod tests;
