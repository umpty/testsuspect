//! Measures the search on invented suites: how often it is right, and how many runs
//! and executed tests it takes, next to a plain bisection. `TRIALS` sets how many
//! suites there are of each kind.
#![forbid(unsafe_code)]

#[path = "../src/hunt/tests/world.rs"]
mod world;

use std::io::{self, Write};

use testsuspect::hunt::{Field, Hunt, Runs, Seen, Verdict};
use world::{Rule, World};

const LIMIT: u32 = 200;
const TRIALS: usize = 2000;
const FILE: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    One,
    OneInFile,
    File,
    Pair,
    Cleaner,
    Random,
}

/// What is wrong with a suite, how often in a hundred runs that shows, and how often
/// the test fails for no reason.
const CASES: [(&str, Kind, u32, u32); 16] = [
    ("one polluter", Kind::One, 100, 0),
    ("one, shows in 90 % of runs", Kind::One, 90, 0),
    ("one, shows in 60 %", Kind::One, 60, 0),
    ("one, shows in 30 %", Kind::One, 30, 0),
    ("one, 80 %, and 10 % alone", Kind::One, 80, 10),
    ("one, 10 tests per file", Kind::OneInFile, 100, 0),
    ("any test of one file", Kind::File, 100, 0),
    ("two that work together", Kind::Pair, 100, 0),
    ("two together, 60 %", Kind::Pair, 60, 0),
    ("a cleaner in between", Kind::Cleaner, 100, 0),
    ("a cleaner, 60 %", Kind::Cleaner, 60, 0),
    ("random, fails in 5 %", Kind::Random, 0, 5),
    ("random, fails in 20 %", Kind::Random, 0, 20),
    ("random, fails in 50 %", Kind::Random, 0, 50),
    ("random, fails in 80 %", Kind::Random, 0, 80),
    ("random, fails in 95 %", Kind::Random, 0, 95),
];

/// What came out of one suite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Right,
    /// No answer, or one that is true and says less.
    Open,
    /// Another reason than the real one.
    Wrong,
    /// A test that has nothing to do with it is named.
    Blamed,
}

fn main() -> io::Result<()> {
    let trials = std::env::var("TRIALS").ok();
    let trials = trials.and_then(|trials| trials.parse().ok());
    let trials = trials.unwrap_or(TRIALS);
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "{:40}{:^42}  {:^35}",
        "", "testsuspect", "plain bisection"
    )?;
    writeln!(
        out,
        "{:40}{:>8}{:>8}{:>8}{:>8}{:>8}{:>9}  {:>8}{:>8}{:>7}{:>9}",
        "", "right", "open", "wrong", "blamed", "runs", "tests", "right", "blamed", "runs", "tests"
    )?;
    for tests in [30, 1000] {
        for (name, kind, rate, chance) in CASES {
            let (mut ours, mut plain) = (Tally::default(), Tally::default());
            for seed in (0..).take(trials) {
                let mut one = world(tests, kind, rate, chance, seed);
                let answer = search(&mut one);
                ours.add(answer, &one);
                let mut one = world(tests, kind, rate, chance, seed);
                let answer = bisect(&mut one);
                plain.add(answer, &one);
            }
            writeln!(
                out,
                "{:40}{:>7.1}%{:>7.1}%{:>7.1}%{:>7.2}%{:>8.1}{:>9.0}  {:>7.1}%{:>7.1}%{:>7.1}{:>9.0}",
                format!("{tests} tests: {name}"),
                ours.share(Answer::Right),
                ours.share(Answer::Open),
                ours.share(Answer::Wrong),
                ours.share(Answer::Blamed),
                ours.runs(),
                ours.executed(),
                plain.share(Answer::Right),
                plain.share(Answer::Blamed),
                plain.runs(),
                plain.executed(),
            )?;
        }
    }
    Ok(())
}

fn world(tests: usize, kind: Kind, rate: u32, chance: u32, seed: u64) -> World {
    let share = |percent: u32| f64::from(percent) / 100.0;
    let mut world = World::new(tests, Rule::Chance, share(rate), share(chance), seed);
    let mut places: Vec<usize> = Vec::new();
    while places.len() < 3 {
        let place = world.below(tests);
        if !places.contains(&place) {
            places.push(place);
        }
    }
    let first = places[0];
    places.sort_unstable();
    world.rule = match kind {
        Kind::One | Kind::OneInFile => Rule::One(first),
        Kind::File => Rule::Group(first / FILE),
        Kind::Pair => Rule::Pair(places[0], places[1]),
        Kind::Cleaner => Rule::Cleaned(places[0], places[1], places[2]),
        Kind::Random => Rule::Chance,
    };
    if matches!(kind, Kind::OneInFile | Kind::File) {
        world.per_group = FILE;
    }
    world
}

fn is_right(rule: Rule, tests: &[usize], whole: &[usize]) -> bool {
    match rule {
        Rule::Chance => false,
        Rule::One(test) => tests == [test] && whole.is_empty(),
        Rule::Pair(first, second) => tests == [first, second],
        Rule::Cleaned(first, _, last) => tests == [last] || tests == [first],
        Rule::Group(group) => matches!(tests, [test] if test / FILE == group) && whole == tests,
    }
}

fn search(world: &mut World) -> Answer {
    let field = world.field();
    let rule = world.rule;
    let Ok(verdict) = Hunt::new(world, field, LIMIT).verdict();
    match verdict {
        Verdict::Caused(cause) if is_right(rule, &cause.tests, &cause.whole) => Answer::Right,
        Verdict::Random { .. } if rule == Rule::Chance => Answer::Right,
        Verdict::Caused(_) => Answer::Blamed,
        Verdict::Random { .. } | Verdict::Remains { .. } => Answer::Wrong,
        Verdict::Always(_) | Verdict::Unseen { .. } | Verdict::Unsure { .. } => Answer::Open,
    }
}

/// What detect-test-pollution does: alone, all, halves, and one last check.
fn bisect(world: &mut World) -> Answer {
    let mut suspects: Vec<usize> = (0..world.tests).collect();
    if world.shows(&[]) || !world.shows(&suspects) {
        return Answer::Open;
    }
    while suspects.len() > 1 {
        let second = suspects.split_off(suspects.len() / 2);
        if !world.shows(&suspects) {
            suspects = second;
        }
    }
    if !world.shows(&suspects) {
        Answer::Open
    } else if is_right(world.rule, &suspects, &[]) {
        Answer::Right
    } else {
        Answer::Blamed
    }
}

#[derive(Default)]
struct Tally {
    answers: Vec<Answer>,
    runs: u32,
    executed: u32,
}

impl Tally {
    fn add(&mut self, answer: Answer, world: &World) {
        self.answers.push(answer);
        self.runs += world.runs;
        self.executed += world.executed;
    }

    fn all(&self) -> f64 {
        f64::from(u32::try_from(self.answers.len()).unwrap_or(u32::MAX))
    }

    fn share(&self, answer: Answer) -> f64 {
        let these = self.answers.iter().filter(|one| **one == answer);
        these.fold(0.0, |share, _| share + 100.0 / self.all())
    }

    fn runs(&self) -> f64 {
        f64::from(self.runs) / self.all()
    }

    fn executed(&self) -> f64 {
        f64::from(self.executed) / self.all()
    }
}
