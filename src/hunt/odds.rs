//! Probabilities: how likely it is that a run shows the effect, and what a
//! number of runs says about that.

/// How often a set of tests that causes the effect may show it. The first is
/// certainty, which most order dependencies are.
const RATES: [f64; 12] = [1.0, 0.95, 0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1, 0.05];
const CERTAIN: f64 = 0.8;
/// How likely it is that the effect never shows without its cause.
const NEVER: f64 = 0.5;
/// How much less a part of the tests shows the effect when no single test is the
/// cause.
const OTHERWISE: f64 = 0.25;

/// A count as a number to calculate with.
pub(crate) fn number(count: usize) -> f64 {
    f64::from(u32::try_from(count).unwrap_or(u32::MAX))
}

/// How often a set of tests was run, and how often that showed the effect.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub shown: u32,
    pub runs: u32,
}

impl Count {
    pub(crate) fn add(&mut self, shown: bool) {
        self.runs += 1;
        self.shown += u32::from(shown);
    }

    pub(crate) fn missed(self) -> u32 {
        self.runs - self.shown
    }

    pub(crate) fn is_mixed(self) -> bool {
        self.shown > 0 && self.missed() > 0
    }

    /// How likely the next run shows the effect, for tests that do not cause it.
    pub(crate) fn chance(self) -> f64 {
        let runs = f64::from(self.runs);
        if self.shown > 0 {
            return (f64::from(self.shown) + 1.0) / (runs + 2.0);
        }
        let sometimes = (1.0 - CERTAIN) / (runs + 1.0);
        sometimes / (CERTAIN + sometimes) / (runs + 2.0)
    }
}

/// The logarithm of 1 / ((n + 1) * (n choose k)): how likely `k` of `n` is when
/// every rate is equally likely.
fn ln_any_rate(count: Count) -> f64 {
    let (n, k) = (count.runs, count.shown.min(count.missed()));
    let choose: f64 = (1..=k)
        .map(|i| (f64::from(n - k + i) / f64::from(i)).ln())
        .sum();
    -(f64::from(n) + 1.0).ln() - choose
}

/// How many times more likely the two counts are when the tests in `with` cause
/// the effect than when they make no difference.
/// `certain` is how likely the cause shows the effect in every run.
pub(crate) fn evidence(with: Count, without: Count, certain: f64) -> f64 {
    let rate = |count: Count| f64::from(count.shown) / f64::from(count.runs.max(1));
    if rate(with) <= rate(without) {
        let runs = f64::from(with.runs.min(without.runs));
        return 1.0 / (1.0 + runs);
    }
    let likely = |count: Count, certain: f64, is_certain: bool| {
        let always = if is_certain { certain } else { 0.0 };
        always + (1.0 - certain) * ln_any_rate(count).exp()
    };
    let differ =
        likely(with, certain, with.missed() == 0) * likely(without, NEVER, without.shown == 0);
    let both = Count {
        shown: with.shown + without.shown,
        runs: with.runs + without.runs,
    };
    differ / ln_any_rate(both).exp()
}

/// What is known about the rate at which the cause shows the effect.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rate([f64; RATES.len()]);

impl Rate {
    pub(crate) fn unknown() -> Self {
        let mut rate = [(1.0 - CERTAIN) / number(RATES.len() - 1); RATES.len()];
        rate[0] = CERTAIN;
        Self(rate)
    }

    pub(crate) fn after(mut self, count: Count) -> Self {
        for _ in 0..count.shown {
            self.update(true);
        }
        for _ in 0..count.missed() {
            self.update(false);
        }
        self
    }

    /// How likely the cause shows the effect in every run, for a comparison.
    pub(crate) fn certain(self) -> f64 {
        self.0[0].min(0.5)
    }

    fn update(&mut self, shown: bool) {
        for (mass, rate) in self.0.iter_mut().zip(RATES) {
            *mass *= if shown { rate } else { 1.0 - rate };
        }
        let total: f64 = self.0.iter().sum();
        self.0.iter_mut().for_each(|mass| *mass /= total);
    }
}

/// What a run says about where the cause is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Covers {
    Cause,
    /// Only this share of the place.
    Part(f64),
    /// All of a set that showed the effect before, so it has the cause wherever
    /// that is.
    Reference,
    Nothing,
}

/// Where the cause is: a probability for each place, together with the rate.
#[derive(Debug, Clone)]
pub(crate) struct Belief {
    places: Vec<[f64; RATES.len()]>,
    /// No single place explains what was seen.
    nowhere: [f64; RATES.len()],
    /// How likely a run without the cause shows the effect.
    chance: f64,
}

impl Belief {
    /// Every place is as likely as its weight says. `somewhere` is how likely it is
    /// that one of them is right.
    pub(crate) fn new(weights: &[f64], somewhere: f64, rate: Rate, chance: f64) -> Self {
        let total: f64 = weights.iter().sum();
        let places = weights
            .iter()
            .map(|weight| rate.0.map(|mass| mass * weight / total * somewhere))
            .collect();
        Self {
            places,
            nowhere: rate.0.map(|mass| mass * (1.0 - somewhere)),
            chance,
        }
    }

    /// Takes in one run. `covers` tells what the run had, if the cause is in this
    /// place.
    pub(crate) fn update(&mut self, covers: impl Fn(usize) -> Covers, shown: bool) {
        let chance = self.chance;
        let odds = |rate: f64| {
            let rate = chance + rate * (1.0 - chance);
            if shown { rate } else { 1.0 - rate }
        };
        let mut is_reference = false;
        for (place, masses) in self.places.iter_mut().enumerate() {
            match covers(place) {
                Covers::Nothing => masses.iter_mut().for_each(|mass| *mass *= odds(0.0)),
                Covers::Cause => weigh(masses, odds),
                Covers::Part(share) => weigh(masses, |rate| odds(rate * share)),
                Covers::Reference => {
                    is_reference = true;
                    weigh(masses, odds);
                }
            }
        }
        let share = if is_reference { 1.0 } else { OTHERWISE };
        weigh(&mut self.nowhere, |rate| odds(rate * share));
        let total: f64 = self.places.iter().flatten().chain(&self.nowhere).sum();
        for mass in self.places.iter_mut().flatten().chain(&mut self.nowhere) {
            *mass /= total;
        }
    }

    pub(crate) fn nowhere(&self) -> f64 {
        self.nowhere.iter().sum()
    }

    /// Whether the effect is likely to show in every run that has the cause.
    pub(crate) fn is_certain(&self) -> bool {
        let certain: f64 = self.places.iter().map(|masses| masses[0]).sum();
        certain + self.nowhere[0] > 0.5
    }

    pub(crate) fn at(&self, place: usize) -> f64 {
        self.places[place].iter().sum()
    }

    /// The most likely place, the last one of equals.
    pub(crate) fn best(&self) -> (usize, f64) {
        (0..self.places.len())
            .map(|place| (place, self.at(place)))
            .fold(
                (0, 0.0),
                |best, next| if next.1 >= best.1 { next } else { best },
            )
    }

    /// How much of the probability a run should cover to learn the most. Less
    /// than half when a miss proves little.
    fn wanted(&self) -> f64 {
        let share = if self.is_certain() { 0.5 } else { 0.42 };
        (1.0 - self.nowhere()) * share
    }

    /// The most likely places that together hold the share to test next, in order.
    pub(crate) fn half(&self) -> Vec<usize> {
        let mut places: Vec<(usize, f64)> = (0..self.places.len())
            .map(|place| (place, self.at(place)))
            .collect();
        places.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));
        let wanted = self.wanted();
        let mut held = 0.0;
        let mut half = Vec::new();
        for (place, mass) in places {
            if !half.is_empty() && held + mass / 2.0 > wanted {
                break;
            }
            held += mass;
            half.push(place);
        }
        half.sort_unstable();
        half
    }

    /// The first place of the tail to test next, the one of two next to the middle
    /// that tells more.
    pub(crate) fn tail(&self) -> usize {
        let last = self.places.len() - 1;
        let wanted = self.wanted();
        let mut held = 0.0;
        for place in (1..=last).rev() {
            held += self.at(place);
            if held > wanted {
                let next = (place + 1).min(last);
                return if self.gain(next) > self.gain(place) {
                    next
                } else {
                    place
                };
            }
        }
        1
    }

    /// How much a run of the tail from this place on is expected to tell.
    fn gain(&self, start: usize) -> f64 {
        let doubt = |chance: f64| {
            let part = |p: f64| if p > 0.0 { -p * p.ln() } else { 0.0 };
            part(chance) + part(1.0 - chance)
        };
        let (mut shown, mut known) = (0.0, 0.0);
        for (place, masses) in self.places.iter().enumerate() {
            for (mass, rate) in masses.iter().zip(RATES) {
                let odds = if place >= start {
                    self.chance + rate * (1.0 - self.chance)
                } else {
                    self.chance
                };
                shown += mass * odds;
                known += mass * doubt(odds);
            }
        }
        doubt(shown.min(1.0)) - known
    }
}

fn weigh(masses: &mut [f64; RATES.len()], odds: impl Fn(f64) -> f64) {
    for (mass, rate) in masses.iter_mut().zip(RATES) {
        *mass *= odds(rate);
    }
}
