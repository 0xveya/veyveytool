//! Check ESD conditions, command guards and target states on both outgoing paths.
use std::collections::BTreeMap;
use veyveytool_esd::{Command, Condition, State, decompile, parse};
use veyveytool_fight::chart::{Exit, Page};
use veyveytool_statefight::{Moves, chart};

struct Check<'a> {
    page: &'a Page,
    entries: BTreeMap<i64, usize>,
    count: usize,
}

impl Check<'_> {
    fn branch(&self, at: usize, code: &[u8]) -> (usize, usize) {
        let Exit::Branch { tests, yes, no, .. } = &self.page.blocks[&at].exit else {
            panic!("{} {at}", self.page.function)
        };
        assert_eq!(tests[0].1, decompile(code));
        (*yes, *no)
    }

    fn commands(&self, mut at: usize, commands: &[Command]) -> Option<usize> {
        for c in commands {
            if c.bank == 5
                && let Some(guard) = c.args.first()
            {
                let (yes, no) = self.branch(at, guard);
                assert!(matches!(self.page.blocks[&yes].exit,Exit::Goto(n) if n==no));
                at = no;
            }
            if (c.bank, c.id) == (7, -1) {
                assert!(matches!(self.page.blocks[&at].exit, Exit::Return));
                return None;
            }
        }
        let Exit::Goto(next) = self.page.blocks[&at].exit else {
            panic!("{} {at}", self.page.function)
        };
        Some(next)
    }

    fn ways(&mut self, mut at: usize, state: &State, ways: &[Condition], fallback: usize) {
        for c in ways {
            self.count += 1;
            let (mut yes, no) = self.branch(at, &c.evaluator);
            if c.target.is_some() && !state.exit.is_empty() {
                yes = self.commands(yes, &state.exit).unwrap();
            }
            if let Some(next) = self.commands(yes, &c.pass) {
                if let Some(target) = c.target {
                    assert_eq!(next, self.entries[&target]);
                } else if c.subconditions.is_empty() {
                    assert_eq!(next, no);
                } else {
                    self.ways(next, state, &c.subconditions, no);
                }
            }
            at = no;
        }
        assert!(matches!(self.page.blocks[&at].exit,Exit::Goto(n) if n==fallback));
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for file in std::env::args().skip(1) {
        let e = parse(&std::fs::read(&file)?)?;
        let chart = chart(&e, &Moves::default());
        assert_eq!(chart.pages.len(), e.groups.len());
        let mut count = 0;
        for (page, states) in chart.pages.iter().zip(e.groups.values()) {
            let mut check = Check {
                page,
                entries: states.keys().enumerate().map(|(i, &s)| (s, i)).collect(),
                count: 0,
            };
            for (&id, state) in states {
                let entry = check.entries[&id];
                assert_eq!(page.blocks[&entry].start, id as usize);
                let Some(during) = check.commands(entry, &state.entry) else {
                    continue;
                };
                let Some(first) = check.commands(during, &state.during) else {
                    continue;
                };
                check.ways(first, state, &state.conditions, during);
            }
            count += check.count;
        }
        println!("{file} {} {count} {}", chart.pages.len(), chart.acts.len());
    }
    Ok(())
}
