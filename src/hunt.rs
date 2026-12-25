//! The search: which tests, run before the subject, change its result.
//!
//! The search only sees whether a run showed the effect. It knows nothing about
//! runners, and it does not trust a single run: every step weighs all the runs so
//! far, and nothing is blamed before fresh runs with and without it differ by more
//! than chance explains.

mod odds;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

pub use odds::Count;
pub(crate) use odds::number;
use odds::{Belief, Covers, Rate, evidence};

/// How much more likely than chance a difference has to be before it is reported.
const PROVEN: f64 = 150.0;
/// How much more likely chance has to be before a difference is given up.
const DISPROVEN: f64 = 0.2;
/// How often the effect has to show again before it is reported.
const ENOUGH: u32 = 3;
/// Evidence that is enough to go on with the search, not to report.
const PLAUSIBLE: f64 = 10.0;
/// How likely it is before any run that one test alone is the cause.
const ONE_CAUSE: f64 = 0.9;
const FIRST_ALONE: u32 = 2;
const ALWAYS_ALONE: u32 = 3;
/// Runs of everything that ran before, until it counts as not reproducible.
const REPRODUCE: u32 = 8;
const COMPARE: u32 = 5;
const COMPARE_MOST: u32 = 16;
/// Runs of tests that are known to have the cause, to learn how often it shows.
const CALIBRATE: u32 = 4;
/// One more of them for so many runs that led nowhere.
const RECALIBRATE: u32 = 10;
const LOCATED: f64 = 0.9;
const NOT_ONE: f64 = 0.5;
const ROUNDS: u32 = 4;
const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
/// Runs of tied tests without the one that may be the cause.
const TIED: u32 = 2;

/// What one run told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// The subject ran and showed the effect.
    Shown,
    /// The subject ran and did not show it.
    Missed,
    /// The run ended in this test, before the subject was reached.
    Blocked(usize),
}

/// Runs the subject after some of the tests that ran before it.
pub trait Runs {
    type Stop;
    /// Runs the tests of `before`, which are in order, and then the subject.
    fn run(&mut self, before: &[usize]) -> Result<Seen, Self::Stop>;

    /// These tests with those that cannot be left out when they run, because the runner
    /// does not tell them apart.
    fn with_tied(&self, before: &[usize]) -> Vec<usize> {
        before.to_vec()
    }
}

/// What the search concludes about the subject.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// These tests together change the result. Each one is needed.
    Caused(Cause),
    /// The subject shows the effect every time, also alone.
    Always(Count),
    /// The subject shows the effect in some runs, also alone, and what runs
    /// before it makes no difference.
    Random { alone: Count, after: Count },
    /// Something that a run leaves behind changes the result of later runs.
    Remains { before: Count, after: Count },
    /// Not even everything that ran before shows the effect.
    Unseen { alone: Count, after: Count },
    /// The limit of runs was reached first.
    Unsure {
        smallest: Option<Vec<usize>>,
        alone: Count,
        after: Count,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cause {
    pub tests: Vec<usize>,
    /// Those of the tests that could not be left out to see whether they are needed.
    pub tied: Vec<usize>,
    /// The groups where any test does it, so that it is the group and not a test.
    pub whole: Vec<usize>,
    /// Fresh runs with these tests.
    pub with: Count,
    /// Fresh runs with one of them left out, the closest to `with` of all.
    pub without: Count,
}

pub(crate) enum Halt<S> {
    Limit,
    Stop(S),
}

/// The tests that ran before the subject, by group, usually by file.
#[derive(Debug, Clone)]
pub struct Field {
    pub groups: Vec<Range<usize>>,
    /// How likely each test is the cause, compared with the others.
    pub weights: Vec<f64>,
}

pub struct Hunt<'a, R: Runs> {
    runs: &'a mut R,
    field: Field,
    limit: u32,
    used: u32,
    counts: BTreeMap<Vec<usize>, Count>,
    blocked: BTreeSet<usize>,
    rate: Rate,
    order: Order,
}

/// Draws the order of the confirming runs, the same one every time.
struct Order(u64);

impl Order {
    fn shuffle(&mut self, items: &mut [usize]) {
        for last in (1..items.len()).rev() {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            let drawn = usize::try_from(self.0 >> 33).unwrap_or_default();
            items.swap(last, drawn % (last + 1));
        }
    }
}

impl<'a, R: Runs> Hunt<'a, R> {
    pub fn new(runs: &'a mut R, field: Field, limit: u32) -> Self {
        Self {
            runs,
            field,
            limit,
            used: 0,
            counts: BTreeMap::new(),
            blocked: BTreeSet::new(),
            rate: Rate::unknown(),
            order: Order(SEED),
        }
    }

    /// Takes in runs of the subject alone from before the search.
    pub fn saw_alone(&mut self, count: Count) {
        self.counts.insert(Vec::new(), count);
    }

    /// Runs until there is a verdict.
    pub fn verdict(&mut self) -> Result<Verdict, R::Stop> {
        match self.search() {
            Ok(verdict) => Ok(verdict),
            Err(Halt::Limit) => Ok(self.unsure()),
            Err(Halt::Stop(stop)) => Err(stop),
        }
    }

    /// The fewest tests that were seen to show the effect so far.
    pub fn smallest(&self) -> Option<&[usize]> {
        self.counts
            .iter()
            .filter(|(tests, count)| count.shown > 0 && !tests.is_empty())
            .map(|(tests, _)| tests.as_slice())
            .min_by_key(|tests| (tests.len(), *tests))
    }

    /// The tests that were left out, because they end the run when some of the others
    /// are missing.
    pub fn left_out(&self) -> impl Iterator<Item = usize> {
        self.blocked.iter().copied()
    }

    /// What to say when nothing can be named.
    pub fn unsure(&self) -> Verdict {
        Verdict::Unsure {
            smallest: self.smallest().map(<[usize]>::to_vec),
            alone: self.count(&[]),
            after: self.count(&self.everything()),
        }
    }

    fn everything(&self) -> Vec<usize> {
        self.field.groups.iter().cloned().flatten().collect()
    }

    /// The runs of these tests, as far as they can run.
    fn count(&self, tests: &[usize]) -> Count {
        let count = self.counts.get(&self.runnable(tests));
        count.copied().unwrap_or_default()
    }

    /// What really runs when these tests are asked for.
    fn runnable(&self, tests: &[usize]) -> Vec<usize> {
        let mut tests = self.runs.with_tied(tests);
        tests.retain(|test| !self.blocked.contains(test));
        tests
    }

    fn probe(&mut self, tests: &[usize]) -> Result<bool, Halt<R::Stop>> {
        loop {
            let tests = self.runnable(tests);
            if self.used >= self.limit {
                return Err(Halt::Limit);
            }
            self.used += 1;
            let shown = match self.runs.run(&tests).map_err(Halt::Stop)? {
                Seen::Shown => true,
                Seen::Missed => false,
                Seen::Blocked(test) => {
                    if !self.blocked.insert(test) {
                        return Err(Halt::Limit);
                    }
                    continue;
                }
            };
            self.counts.entry(tests).or_default().add(shown);
            return Ok(shown);
        }
    }

    fn search(&mut self) -> Result<Verdict, Halt<R::Stop>> {
        while self.count(&[]).runs < FIRST_ALONE {
            self.probe(&[])?;
        }
        while self.count(&[]).missed() == 0 && self.count(&[]).runs < ALWAYS_ALONE {
            self.probe(&[])?;
        }
        if self.count(&[]).missed() == 0 {
            return Ok(Verdict::Always(self.count(&[])));
        }
        for _ in 0..ROUNDS {
            if self.count(&[]).is_mixed()
                && let Some(verdict) = self.compare()?
            {
                return Ok(verdict);
            }
            let Some(located) = self.locate()? else {
                let after = self.count(&self.everything());
                let alone = self.count(&[]);
                if alone.shown > 0 {
                    continue;
                }
                return Ok(Verdict::Unseen { alone, after });
            };
            if !located.tests.is_empty()
                && let Some(verdict) = self.confirm(located)?
            {
                return Ok(verdict);
            }
        }
        Err(Halt::Limit)
    }

    /// Decides whether everything that ran before makes a difference for a subject
    /// that shows the effect alone in some runs. Returns nothing when it does.
    fn compare(&mut self) -> Result<Option<Verdict>, Halt<R::Stop>> {
        let everything = self.everything();
        loop {
            let (alone, after) = (self.count(&[]), self.count(&everything));
            let odds = evidence(after, alone, self.rate.certain());
            if after.runs >= COMPARE && odds >= PLAUSIBLE {
                return Ok(None);
            }
            if after.runs >= COMPARE && odds <= DISPROVEN || after.runs >= COMPARE_MOST {
                return Ok(Some(Verdict::Random { alone, after }));
            }
            if after.runs < alone.runs {
                self.probe(&everything)?;
            } else {
                self.probe(&[])?;
            }
        }
    }

    /// Finds tests that show the effect together, as few as possible. Returns
    /// nothing when the effect does not show at all.
    fn locate(&mut self) -> Result<Option<Located>, Halt<R::Stop>> {
        let groups: Vec<Vec<usize>> = self
            .field
            .groups
            .iter()
            .map(|group| group.clone().collect())
            .collect();
        let Some(groups) = self.narrow(groups)? else {
            return Ok(None);
        };
        let suspects: Vec<usize> = groups.iter().flatten().copied().collect();
        if groups.iter().all(|group| group.len() == 1) {
            return Ok(Some(Located {
                tests: suspects,
                whole: Vec::new(),
            }));
        }
        let before = self.missed_within(&suspects);
        let tests = suspects.iter().map(|test| vec![*test]).collect();
        let Some(tests) = self.narrow(tests)? else {
            return Ok(None);
        };
        let tests: Vec<usize> = tests.into_iter().flatten().collect();
        let mut whole = Vec::new();
        if let [test] = tests[..]
            && self.missed_within(&suspects) == before
            && let Some(other) = suspects
                .iter()
                .find(|other| !self.runnable(&[**other]).contains(&test))
            && self.probe(&[*other])?
        {
            whole.clone_from(&tests);
        }
        Ok(Some(Located { tests, whole }))
    }

    /// How many runs of a part of these tests did not show the effect.
    fn missed_within(&self, suspects: &[usize]) -> u32 {
        self.counts
            .iter()
            .filter(|(tests, _)| {
                !tests.is_empty()
                    && tests
                        .iter()
                        .all(|test| suspects.binary_search(test).is_ok())
            })
            .map(|(_, count)| count.missed())
            .sum()
    }

    /// Finds the items, each some tests in order, that show the effect together.
    fn narrow(&mut self, items: Vec<Vec<usize>>) -> Result<Option<Vec<Vec<usize>>>, Halt<R::Stop>> {
        if items.is_empty() {
            return Ok(None);
        }
        if let Some(one) = self.find_one(&items)? {
            return Ok(Some(vec![items[one].clone()]));
        }
        let all: Vec<usize> = items.iter().flatten().copied().collect();
        while self.reference(&all) == all && self.count(&all).shown == 0 {
            if self.is_gone(&all) {
                return Ok(None);
            }
            self.probe(&all)?;
        }
        let smallest = self.reference(&all);
        self.learn(&smallest);
        let items = items
            .into_iter()
            .filter(|item| has_part_of(&smallest, item))
            .collect();
        self.find_several(items).map(Some)
    }

    /// Whether these tests were run often enough without the effect.
    fn is_gone(&self, tests: &[usize]) -> bool {
        let count = self.count(tests);
        count.shown == 0 && count.runs >= REPRODUCE
    }

    fn belief(&self, weights: &[f64], somewhere: f64) -> Belief {
        Belief::new(weights, somewhere, self.rate, self.count(&[]).chance())
    }

    /// Looks for one item that shows the effect by itself, by halves.
    fn find_one(&mut self, items: &[Vec<usize>]) -> Result<Option<usize>, Halt<R::Stop>> {
        let weights: Vec<f64> = items.iter().map(|item| self.weight(item)).collect();
        let all: Vec<usize> = items.iter().flatten().copied().collect();
        let mut belief = self.belief(&weights, ONE_CAUSE);
        let everything = self.runnable(&all).len();
        for (tests, count) in &self.counts {
            if tests.is_empty() {
                continue;
            }
            let is_all = tests.len() >= everything;
            let covers = |item: usize| match covered(tests, &items[item]) {
                Covers::Cause | Covers::Part(_) if is_all => Covers::Reference,
                covers => covers,
            };
            (0..count.shown).for_each(|_| belief.update(covers, true));
            (0..count.missed()).for_each(|_| belief.update(covers, false));
        }
        let begun = self.used;
        loop {
            if belief.nowhere() > NOT_ONE || self.is_gone(&all) {
                return Ok(None);
            }
            let (best, mass) = belief.best();
            if mass > LOCATED && self.count(&items[best]).shown > 0 {
                let tied = self.tied_to(&items[best]);
                let without = self.count(&tied);
                if tied.is_empty() || without.shown == 0 && without.runs >= TIED {
                    self.learn(&items[best]);
                    return Ok(Some(best));
                }
                if without.shown == 0 {
                    self.watch(&tied, items, &mut belief)?;
                    continue;
                }
            }
            let reference = self.reference(&all);
            let enough = if self.count(&reference).shown == 0 {
                REPRODUCE
            } else {
                CALIBRATE.max((self.used - begun) / RECALIBRATE)
            };
            if !belief.is_certain() && self.count(&reference).runs < enough {
                let shown = self.probe(&reference)?;
                belief.update(
                    |item| {
                        if has_part_of(&reference, &items[item]) {
                            Covers::Reference
                        } else {
                            Covers::Nothing
                        }
                    },
                    shown,
                );
                continue;
            }
            let half = belief.half();
            let mut tests: Vec<usize> = half
                .iter()
                .flat_map(|item| &items[*item])
                .copied()
                .collect();
            let tied = self.tied_to(&tests);
            if !tied.is_empty() && self.count(&tied).runs < TIED {
                let runs = self.runnable(&tests);
                let covered = (0..items.len()).filter(|item| has_part_of(&runs, &items[*item]));
                let mass: f64 = covered.map(|item| belief.at(item)).sum();
                if mass > LOCATED * (1.0 - belief.nowhere()) {
                    // This run would have nearly all suspects and tell nothing.
                    tests = tied;
                }
            }
            self.watch(&tests, items, &mut belief)?;
        }
    }

    /// Runs the tests and weighs what that says about each item.
    fn watch(
        &mut self,
        tests: &[usize],
        items: &[Vec<usize>],
        belief: &mut Belief,
    ) -> Result<(), Halt<R::Stop>> {
        let shown = self.probe(tests)?;
        // A test that had to be left out counts as tried, or it would be chosen for ever.
        let tests = self.runs.with_tied(tests);
        belief.update(|item| covered(&tests, &items[item]), shown);
        Ok(())
    }

    /// The tests that run too when these are asked for.
    fn tied_to(&self, tests: &[usize]) -> Vec<usize> {
        let mut runs = self.runnable(tests);
        runs.retain(|test| !tests.contains(test));
        runs
    }

    /// The fewest of these tests that are known to have the cause.
    fn reference(&self, all: &[usize]) -> Vec<usize> {
        self.counts
            .iter()
            .filter(|(tests, count)| {
                count.shown > 0
                    && !tests.is_empty()
                    && tests.iter().all(|test| all.binary_search(test).is_ok())
            })
            .map(|(tests, _)| tests)
            .min_by_key(|tests| tests.len())
            .map_or_else(|| all.to_vec(), Clone::clone)
    }

    fn weight(&self, item: &[usize]) -> f64 {
        item.iter().map(|test| self.field.weights[*test]).sum()
    }

    /// Learns the rate from all runs that had these tests, without the one that chose
    /// them.
    fn learn(&mut self, tests: &[usize]) {
        let mut all = Count::default();
        for (others, count) in &self.counts {
            if tests.iter().all(|test| others.binary_search(test).is_ok()) {
                all.shown += count.shown;
                all.runs += count.runs;
            }
        }
        self.rate = Rate::unknown().after(Count {
            shown: all.shown.saturating_sub(1),
            runs: all.runs.saturating_sub(1),
        });
    }

    /// Finds the items that are needed together, the last one first: the shortest
    /// tail that still shows the effect starts with one of them.
    fn find_several(&mut self, items: Vec<Vec<usize>>) -> Result<Vec<Vec<usize>>, Halt<R::Stop>> {
        let mut needed: Vec<Vec<usize>> = Vec::new();
        let mut rest = items;
        loop {
            let mut weights = vec![1.0; rest.len()];
            weights.push(if needed.is_empty() {
                1e-3
            } else {
                number(rest.len().max(1))
            });
            let mut belief = self.belief(&weights, 1.0);
            let start = loop {
                let (best, mass) = belief.best();
                if mass > LOCATED {
                    break best;
                }
                let tail = belief.tail();
                let tests = joined(&needed, &rest[tail..]);
                let shown = self.probe(&tests)?;
                let runs = self.runnable(&tests);
                let first = (0..tail).find(|place| has_part_of(&runs, &rest[*place]));
                belief.update(
                    |place| {
                        if place >= tail {
                            Covers::Cause
                        } else if shown && first.is_some_and(|first| place >= first) {
                            Covers::Part(0.5)
                        } else {
                            Covers::Nothing
                        }
                    },
                    shown,
                );
            };
            if start == rest.len() {
                needed.sort();
                return Ok(needed);
            }
            needed.push(rest[start].clone());
            rest.drain(..=start);
        }
    }

    /// Runs the tests and the same tests with one left out, in turn, until chance
    /// is no longer an explanation. Returns nothing when the search has to go on.
    fn confirm(&mut self, located: Located) -> Result<Option<Verdict>, Halt<R::Stop>> {
        let Located { tests, mut whole } = located;
        let mut tests = self.runnable(&tests);
        if tests.len() > 1 {
            whole.clear();
        }
        self.learn(&tests);
        let certain = self.rate.certain();
        let early = self.count(&[]);
        let mut with = Count::default();
        let mut parts = self.parts(&tests);
        loop {
            // Always the same turns could follow a rhythm of the runner, such as starting
            // with what failed last time, and take that for a cause.
            let mut turns: Vec<usize> = (0..=tests.len()).collect();
            self.order.shuffle(&mut turns);
            for turn in turns {
                if turn == tests.len() {
                    with.add(self.probe(&tests)?);
                } else if let Some(part) = parts[turn]
                    && evidence(with, part, certain) < PROVEN
                {
                    let mut others = tests.clone();
                    others.remove(turn);
                    let shown = self.probe(&others)?;
                    if let Some(part) = &mut parts[turn] {
                        part.add(shown);
                    }
                }
            }
            if tests.len() == 1
                && let Some(after) = self.remains(early)?
            {
                let before = early;
                return Ok(Some(Verdict::Remains { before, after }));
            }
            let odds = |part: &Count| evidence(with, *part, certain);
            if with.shown >= ENOUGH && parts.iter().flatten().all(|part| odds(part) >= PROVEN) {
                let least = parts.iter().flatten().copied();
                let without = least
                    .min_by(|a, b| odds(a).total_cmp(&odds(b)))
                    .unwrap_or_default();
                let tied = parts.iter().zip(&tests);
                let tied = tied.filter(|(part, _)| part.is_none());
                return Ok(Some(Verdict::Caused(Cause {
                    tied: tied.map(|(_, test)| *test).collect(),
                    tests,
                    whole,
                    with,
                    without,
                })));
            }
            let same = parts.iter().position(|part| {
                part.is_some_and(|part| part.shown > 0 && odds(&part) <= DISPROVEN)
            });
            if let Some(same) = same
                && tests.len() > 1
            {
                tests.remove(same);
                with = Count::default();
                parts = self.parts(&tests);
            } else if same.is_some() || (with.shown == 0 && with.runs >= REPRODUCE) {
                self.rate = Rate::unknown();
                return Ok(None);
            }
        }
    }

    /// Nothing seen yet for each of the tests left out, except for a single one, where
    /// that is the subject alone. No count at all for a test that cannot be left out.
    fn parts(&self, tests: &[usize]) -> Vec<Option<Count>> {
        if tests.len() == 1 {
            return vec![Some(self.count(&[]))];
        }
        let can_go = |left_out: usize| {
            let mut others = tests.to_vec();
            let test = others.remove(left_out);
            !self.runnable(&others).contains(&test)
        };
        (0..tests.len())
            .map(|left_out| can_go(left_out).then(Count::default))
            .collect()
    }

    /// Tells whether the subject shows the effect alone since the tests ran, every
    /// time, while it did not do so before.
    fn remains(&mut self, early: Count) -> Result<Option<Count>, Halt<R::Stop>> {
        loop {
            let now = self.count(&[]);
            let late = Count {
                shown: now.shown - early.shown,
                runs: now.runs - early.runs,
            };
            if early.shown > 0 || late.missed() > 0 || late.runs < 2 {
                return Ok(None);
            }
            if evidence(late, early, 0.5) >= PROVEN {
                return Ok(Some(late));
            }
            self.probe(&[])?;
        }
    }
}

struct Located {
    tests: Vec<usize>,
    whole: Vec<usize>,
}

/// How much of the item is among these tests, which are in order.
fn covered(tests: &[usize], item: &[usize]) -> Covers {
    let there = item.iter().filter(|test| tests.binary_search(test).is_ok());
    match there.count() {
        0 => Covers::Nothing,
        all if all == item.len() => Covers::Cause,
        some => Covers::Part(number(some) / number(item.len())),
    }
}

/// Whether any test of the item is among these tests, which are in order.
fn has_part_of(tests: &[usize], item: &[usize]) -> bool {
    item.iter().any(|test| tests.binary_search(test).is_ok())
}

fn joined(needed: &[Vec<usize>], rest: &[Vec<usize>]) -> Vec<usize> {
    let mut tests: Vec<usize> = needed.iter().chain(rest).flatten().copied().collect();
    tests.sort_unstable();
    tests
}
