//! Invented suites with a known cause, to measure the search on.

use std::convert::Infallible;

use super::{Field, Runs, Seen};

/// What makes the subject show the effect.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Rule {
    /// Nothing but chance.
    Chance,
    One(usize),
    /// Only both together.
    Pair(usize, usize),
    /// The first and the last do, and the one between undoes it.
    Cleaned(usize, usize, usize),
    /// Every test of the group with this number.
    Group(usize),
}

pub(crate) struct World {
    pub(crate) tests: usize,
    pub(crate) per_group: usize,
    pub(crate) rule: Rule,
    /// How often the effect shows with the cause.
    pub(crate) rate: f64,
    /// How often it shows without.
    pub(crate) chance: f64,
    pub(crate) state: u64,
    pub(crate) runs: u32,
    pub(crate) executed: u32,
}

impl World {
    pub(crate) fn new(tests: usize, rule: Rule, rate: f64, chance: f64, seed: u64) -> Self {
        Self {
            tests,
            per_group: 1,
            rule,
            rate,
            chance,
            state: seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1,
            runs: 0,
            executed: 0,
        }
    }

    pub(crate) fn field(&self) -> Field {
        let starts = (0..self.tests).step_by(self.per_group);
        Field {
            groups: starts
                .map(|start| start..(start + self.per_group).min(self.tests))
                .collect(),
            weights: vec![1.0; self.tests],
        }
    }

    fn bits(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        u32::try_from((mixed ^ (mixed >> 31)) >> 32).unwrap_or_default()
    }

    pub(crate) fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.bits()).unwrap_or_default() % limit
    }

    fn has_cause(&self, before: &[usize]) -> bool {
        let has = |test: usize| before.contains(&test);
        match self.rule {
            Rule::Chance => false,
            Rule::One(test) => has(test),
            Rule::Pair(first, second) => has(first) && has(second),
            Rule::Cleaned(first, cleaner, last) => has(last) || (has(first) && !has(cleaner)),
            Rule::Group(group) => before.iter().any(|test| test / self.per_group == group),
        }
    }

    pub(crate) fn shows(&mut self, before: &[usize]) -> bool {
        self.runs += 1;
        self.executed += u32::try_from(before.len() + 1).unwrap_or(u32::MAX);
        let rate = if self.has_cause(before) {
            self.rate
        } else {
            self.chance
        };
        f64::from(self.bits()) < rate * f64::from(u32::MAX)
    }
}

impl Runs for World {
    type Stop = Infallible;

    fn run(&mut self, before: &[usize]) -> Result<Seen, Infallible> {
        Ok(if self.shows(before) {
            Seen::Shown
        } else {
            Seen::Missed
        })
    }
}
