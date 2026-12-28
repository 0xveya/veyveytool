use super::{Action, Chart, Condition, Exit, Signal};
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

impl Chart {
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

    /// Use the animation set with the most matching signals, falling back
    /// to set zero for missing animations, as in the inspector.
    pub fn tie_signals(&mut self, started: &BTreeMap<u64, Vec<i64>>) {
        const SET: u64 = 1_000_000;
        let wanted: BTreeSet<_> = self.signals.iter().filter_map(|s| s.effect).collect();
        let mut matches = BTreeMap::<u64, BTreeSet<i64>>::new();
        for (id, effects) in started {
            matches
                .entry(id / SET)
                .or_default()
                .extend(effects.iter().filter(|e| wanted.contains(e)));
        }
        let own = matches
            .iter()
            .max_by_key(|(set, effects)| (effects.len(), std::cmp::Reverse(*set)))
            .map_or(0, |(s, _)| *s);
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
