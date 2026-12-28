use super::{Action, Chart, Condition, Exit, Id, Page, Signal};
use crate::act_number;
use std::collections::{BTreeMap, BTreeSet};

impl Condition {
    fn visit(&self, positive: bool, f: &mut impl FnMut(&Self, bool)) {
        match self {
            Self::All(parts) | Self::Any(parts) => {
                for part in parts {
                    part.visit(positive, f);
                }
            }
            Self::Not(c) => c.visit(!positive, f),
            c => f(c, positive),
        }
    }
}

impl Page {
    fn reachable(&self, entry: usize) -> BTreeSet<usize> {
        let mut todo = vec![entry];
        let mut seen = BTreeSet::new();
        while let Some(at) = todo.pop() {
            if !seen.insert(at) {
                continue;
            }
            if let Some(b) = self.blocks.get(&at) {
                match b.exit {
                    Exit::Branch { yes, no, .. } => todo.extend([yes, no]),
                    Exit::Goto(next) => todo.push(next),
                    Exit::Return => {}
                }
            }
        }
        seen
    }

    fn inline_pick(&self, at: usize) -> Option<(u32, usize, usize)> {
        let Exit::Branch { tests, yes, no, .. } = &self.blocks.get(&at)?.exit else {
            return None;
        };
        let [(_, test)] = tests.as_slice() else {
            return None;
        };
        Some((crate::eval::Interp::inline_act(test)?, *yes, *no))
    }

    // Only the part exclusive to this choice belongs to the act. The joined
    // tail often contains another roll for movement after any attack.
    fn inline_paths(&self) -> impl Iterator<Item = (u32, usize, usize)> + '_ {
        self.blocks
            .keys()
            .filter_map(|&at| self.inline_pick(at))
            .flat_map(|(act, yes, no)| {
                let last =
                    self.inline_pick(no)
                        .is_none()
                        .then_some((act.saturating_add(1), no, yes));
                std::iter::once((act, yes, no)).chain(last)
            })
    }
}

impl Chart {
    /// Entry blocks for older scripts whose acts are written inside Activate.
    pub fn inline_acts(&self) -> BTreeMap<u32, Id> {
        let Some(page) = self.neutral else {
            return BTreeMap::new();
        };
        self.pages[page]
            .inline_paths()
            .filter(|(act, ..)| self.acts.get(act).is_some_and(|a| a.page.is_none()))
            .map(|(act, block, _)| (act, Id { page, block }))
            .collect()
    }

    pub(super) fn index(&mut self) {
        let mut watched = BTreeSet::new();
        let mut set = BTreeSet::new();
        let mut reset = BTreeSet::new();
        let mut increased = BTreeSet::new();
        let mut cleared = BTreeSet::new();
        for (i, p) in self.pages.iter().enumerate() {
            if p.function.ends_with("_Activate") || p.function.ends_with(".Activate") {
                self.neutral.get_or_insert(i);
            }
            if p.function.ends_with("Interrupt") || p.function.ends_with("Interupt") {
                self.interrupt.get_or_insert(i);
            }
            if let Some(act) = act_number(&p.function) {
                self.acts.entry(act).or_default().page = Some(i);
            }
            for step in p.blocks.values().flat_map(|b| &b.steps) {
                match &step.action {
                    Action::Observe { who, effect } if who == "TARGET_SELF" => {
                        watched.insert(*effect);
                    }
                    Action::SetCounter { key, value } if value == "1" => {
                        set.insert(key.clone());
                    }
                    Action::SetCounter { key, value }
                        if value == "0" && Some(i) == self.neutral =>
                    {
                        reset.insert(key.clone());
                    }
                    Action::SetCounter { key, value } if value == "0" => {
                        cleared.insert(key.clone());
                    }
                    Action::SetCounter { key, value }
                        if value.contains(&format!("GetNumber({key}) + ")) =>
                    {
                        increased.insert(key.clone());
                    }
                    Action::Register { act, function } => {
                        if let Some(page) = self.pages.iter().position(|p| p.function == *function)
                        {
                            self.acts.entry(*act).or_default().page = Some(page);
                        }
                    }
                    Action::Default { act, args } => {
                        let entry = self.acts.entry(*act).or_default();
                        entry.defaults.clone_from(args);
                        if let Some(id) = args.get(2).and_then(|v| v.parse().ok()) {
                            entry.animations.push(id);
                        }
                    }
                    Action::Weight { act, .. } | Action::Act(act) => {
                        self.acts.entry(*act).or_default();
                    }
                    _ => {}
                }
            }
        }
        for act in self.acts.values_mut() {
            let Some(page) = act.page else { continue };
            for step in self.pages[page].blocks.values().flat_map(|b| &b.steps) {
                if let Action::Goal {
                    animation: Some(id),
                    ..
                } = step.action
                    && !act.animations.contains(&id)
                {
                    act.animations.push(id);
                }
            }
        }
        if let Some(page) = self.neutral {
            let p = &self.pages[page];
            for (id, entry, other) in p.inline_paths() {
                let Some(act) = self.acts.get_mut(&id).filter(|a| a.page.is_none()) else {
                    continue;
                };
                for at in p.reachable(entry).difference(&p.reachable(other)) {
                    if let Some(b) = p.blocks.get(at) {
                        for step in &b.steps {
                            if let Action::Goal {
                                animation: Some(id),
                                ..
                            } = step.action
                                && !act.animations.contains(&id)
                            {
                                act.animations.push(id);
                            }
                        }
                    }
                }
            }
        }
        for page in [self.neutral, self.interrupt].into_iter().flatten() {
            for b in self.pages[page].blocks.values() {
                let Exit::Branch { condition, yes, .. } = &b.exit else {
                    continue;
                };
                let mut phase = false;
                let mut opener = false;
                condition.visit(true, &mut |c, positive| {
                    use Condition::*;
                    if Some(page) == self.interrupt {
                        // An excluded effect cannot start this follow-up.
                        if !positive {
                            return;
                        }
                        let (name, effect) = match c {
                            Interrupt(n) => (n.clone(), None),
                            Activated(id) => {
                                ("GetSpecialEffectActivateInterruptId".to_owned(), Some(*id))
                            }
                            HasEffect { who, id }
                                if who == "TARGET_SELF" && watched.contains(id) =>
                            {
                                ("HasSpecialEffectId".to_owned(), Some(*id))
                            }
                            _ => return,
                        };
                        self.signals.push(Signal {
                            name,
                            effect,
                            at: b.id,
                            animations: Vec::new(),
                        });
                    } else {
                        match c {
                            HpShare { .. } => phase = true,
                            HasEffect { who, .. } if who == "TARGET_SELF" => phase = true,
                            Counter { key, .. }
                                if increased.contains(key) && cleared.contains(key) =>
                            {
                                phase = true
                            }
                            Counter { key, op, value }
                                if op == "=="
                                    && value == "0"
                                    && set.contains(key)
                                    && !reset.contains(key) =>
                            {
                                opener = true
                            }
                            _ => {}
                        }
                    }
                });
                if phase {
                    self.phases.push(b.id);
                }
                if opener
                    && self.pages[page].blocks.get(yes).is_some_and(|target| {
                        target.steps.iter().any(|s| match &s.action {
                            Action::Weight { value, .. } => value != "0",
                            Action::Act(_) | Action::Goal { .. } => true,
                            _ => false,
                        })
                    })
                {
                    self.openers.push(b.id);
                }
            }
        }
    }

    fn animation_set(&self, started: &BTreeMap<u64, Vec<i64>>) -> u64 {
        const SET: u64 = 1_000_000;
        let wanted: BTreeSet<_> = self.signals.iter().filter_map(|s| s.effect).collect();
        let mut matches = BTreeMap::<u64, BTreeSet<i64>>::new();
        for (id, effects) in started {
            matches
                .entry(id / SET)
                .or_default()
                .extend(effects.iter().filter(|e| wanted.contains(e)));
        }
        matches
            .iter()
            .max_by_key(|(set, effects)| (effects.len(), std::cmp::Reverse(*set)))
            .map_or(0, |(s, _)| *s)
    }

    /// Signals in animation event order. Multiple tests of one effect keep
    /// their source order. The caller supplies the effects in playback order.
    pub fn signals_for(&self, animation: u32, started: &BTreeMap<u64, Vec<i64>>) -> Vec<&Signal> {
        let id = u64::from(animation);
        let set = self.animation_set(started);
        started
            .get(&(set * 1_000_000 + id))
            .or_else(|| started.get(&id))
            .into_iter()
            .flatten()
            .flat_map(|effect| {
                self.signals
                    .iter()
                    .filter(move |s| s.effect == Some(*effect))
            })
            .collect()
    }

    /// Use the animation set with the most matching signals, falling back
    /// to set zero for missing animations.
    pub fn tie_signals(&mut self, started: &BTreeMap<u64, Vec<i64>>) {
        const SET: u64 = 1_000_000;
        let own = self.animation_set(started);
        let mut by_effect = BTreeMap::<i64, Vec<u32>>::new();
        for (id, effects) in started {
            if id / SET == own || (id / SET == 0 && !started.contains_key(&(own * SET + id))) {
                for e in effects {
                    by_effect.entry(*e).or_default().push((id % SET) as u32);
                }
            }
        }
        for signal in &mut self.signals {
            signal.animations = signal
                .effect
                .and_then(|id| by_effect.get(&id))
                .cloned()
                .unwrap_or_default();
        }
    }
}
