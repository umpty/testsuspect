use super::*;

mod world;
use world::{Rule, World};

const TRIALS: usize = 150;
/// Two in a hundred. The benchmark measures it on many more suites.
const MOST_WRONG: usize = 3;

fn verdict(world: &mut World) -> Verdict {
    let field = world.field();
    Hunt::new(world, field, 300).verdict().unwrap()
}

fn causes(verdict: &Verdict) -> Option<&[usize]> {
    match verdict {
        Verdict::Caused(cause) => Some(&cause.tests),
        _ => None,
    }
}

#[test]
fn finds_every_place_of_a_certain_cause_in_about_as_many_runs_as_a_bisection() {
    let mut runs = 0;
    for place in 0..64 {
        let mut world = World::new(64, Rule::One(place), 1.0, 0.0, 1);
        assert_eq!(causes(&verdict(&mut world)), Some(&[place][..]));
        runs += world.runs;
    }
    // A bisection takes two runs to begin, six for the halves and one to check.
    assert!(runs / 64 <= 9 + 6, "{} runs", f64::from(runs) / 64.0);
}

#[test]
fn finds_two_causes_that_only_work_together() {
    for (first, second) in [(0, 1), (0, 63), (31, 32), (62, 63), (5, 40)] {
        let mut world = World::new(64, Rule::Pair(first, second), 1.0, 0.0, 1);
        assert_eq!(causes(&verdict(&mut world)), Some(&[first, second][..]));
        assert!(world.runs < 60, "{} runs", world.runs);
    }
}

#[test]
fn a_test_that_undoes_the_effect_is_no_hindrance() {
    for (first, cleaner, last) in [(0, 1, 2), (3, 30, 63), (61, 62, 63), (10, 11, 40)] {
        let mut world = World::new(64, Rule::Cleaned(first, cleaner, last), 1.0, 0.0, 1);
        let verdict = verdict(&mut world);
        assert_eq!(causes(&verdict), Some(&[last][..]));
    }
}

#[test]
fn a_group_of_which_any_test_is_enough_is_named_as_a_group() {
    let mut world = World::new(60, Rule::Group(3), 1.0, 0.0, 1);
    world.per_group = 10;
    let Verdict::Caused(cause) = verdict(&mut world) else {
        panic!("not found");
    };
    assert_eq!(cause.whole, cause.tests);
    assert_eq!(cause.whole[0] / 10, 3);

    let mut world = World::new(60, Rule::One(39), 1.0, 0.0, 1);
    world.per_group = 10;
    let Verdict::Caused(cause) = verdict(&mut world) else {
        panic!("not found");
    };
    assert_eq!((cause.tests, cause.whole), (vec![39], vec![]));
}

/// Counts right answers, honest ones and wrong ones.
fn tally(tests: usize, rate: f64, chance: f64, rule: impl Fn(usize) -> Rule) -> [usize; 3] {
    let mut counts = [0; 3];
    for seed in (0..).take(TRIALS) {
        let mut world = World::new(tests, Rule::Chance, rate, chance, seed);
        let place = world.below(tests - 1);
        world.rule = rule(place);
        let expected = match world.rule {
            Rule::One(place) => vec![place],
            Rule::Pair(first, second) => vec![first, second],
            _ => Vec::new(),
        };
        let answer = match verdict(&mut world) {
            Verdict::Caused(cause) if cause.tests == expected => 0,
            Verdict::Random { .. } if expected.is_empty() => 0,
            Verdict::Caused(_) => 2,
            _ => 1,
        };
        counts[answer] += 1;
    }
    counts
}

#[test]
fn a_cause_that_shows_in_some_runs_is_found_and_nothing_else_is_blamed() {
    for (rate, chance) in [(0.9, 0.0), (0.6, 0.0), (0.4, 0.0), (0.9, 0.1)] {
        let [right, _, wrong] = tally(200, rate, chance, Rule::One);
        assert!(right * 100 >= TRIALS * 90, "{rate}: {right} right");
        assert!(wrong <= MOST_WRONG, "{rate}: {wrong} wrong");
    }
    let [right, _, wrong] = tally(50, 0.6, 0.0, |place| Rule::Pair(place, place + 1));
    assert!(right * 100 >= TRIALS * 90, "{right} right");
    assert!(wrong <= MOST_WRONG, "{wrong} wrong");
}

#[test]
fn chance_blames_nobody() {
    for chance in [0.02, 0.1, 0.3, 0.5, 0.7, 0.9] {
        let [_, _, wrong] = tally(100, 0.0, chance, |_| Rule::Chance);
        assert!(wrong <= MOST_WRONG, "{chance}: {wrong} wrong");
    }
}

/// Runs a rule that is not a [`World`].
struct Script<F>(F, u32);

impl<F: FnMut(&[usize]) -> Seen> Runs for Script<F> {
    type Stop = u32;

    fn run(&mut self, before: &[usize]) -> Result<Seen, u32> {
        self.1 += 1;
        if self.1 > 200 {
            return Err(self.1);
        }
        Ok((self.0)(before))
    }
}

fn hunt<F: FnMut(&[usize]) -> Seen>(tests: usize, limit: u32, rule: F) -> Result<Verdict, u32> {
    let field = Field {
        groups: (0..tests).map(|test| test..test + 1).collect(),
        weights: vec![1.0; tests],
    };
    Hunt::new(&mut Script(rule, 0), field, limit).verdict()
}

fn seen(is_shown: bool) -> Seen {
    if is_shown { Seen::Shown } else { Seen::Missed }
}

#[test]
fn a_subject_that_never_needs_the_others_is_told_after_three_runs() {
    let count = Count { shown: 3, runs: 3 };
    assert_eq!(hunt(9, 100, |_| Seen::Shown), Ok(Verdict::Always(count)));
}

#[test]
fn what_a_run_leaves_behind_is_told_from_an_order() {
    let mut is_left = false;
    let verdict = hunt(40, 100, |before| {
        is_left |= before.contains(&25);
        seen(is_left)
    });
    let Ok(Verdict::Remains { before, after }) = verdict else {
        panic!("{verdict:?}");
    };
    assert_eq!((before.shown, after.missed()), (0, 0));
    assert!(after.runs >= 3);
}

#[test]
fn an_effect_that_does_not_come_back_is_told_after_a_few_runs() {
    let mut runs = 0;
    let verdict = hunt(40, 100, |_| {
        runs += 1;
        Seen::Missed
    });
    assert!(matches!(verdict, Ok(Verdict::Unseen { .. })), "{verdict:?}");
    assert!(runs < 20, "{runs} runs");
    assert!(matches!(
        hunt(0, 100, |_| Seen::Missed),
        Ok(Verdict::Unseen { .. })
    ));
}

#[test]
fn a_test_that_ends_the_run_is_left_out() {
    // Test 5 ends the run unless test 2 is there.
    let verdict = hunt(30, 100, |before| {
        if before.contains(&5) && !before.contains(&2) {
            Seen::Blocked(5)
        } else {
            seen(before.contains(&9))
        }
    });
    assert_eq!(causes(&verdict.unwrap()), Some(&[9][..]));
}

#[test]
fn the_limit_ends_the_search_with_what_is_known() {
    let mut runs = 0;
    let verdict = hunt(100, 6, |before| {
        runs += 1;
        seen(before.contains(&70))
    });
    let Ok(Verdict::Unsure {
        smallest: Some(tests),
        ..
    }) = verdict
    else {
        panic!("{verdict:?}");
    };
    assert!(tests.contains(&70) && tests.len() < 50);
    assert_eq!(runs, 6);
}

#[test]
fn a_likely_test_is_tried_first() {
    let mut field = World::new(1000, Rule::Chance, 1.0, 0.0, 1).field();
    field.weights[300] = 1000.0;
    let mut world = World::new(1000, Rule::One(300), 1.0, 0.0, 1);
    let verdict = Hunt::new(&mut world, field, 100).verdict().unwrap();
    assert_eq!(causes(&verdict), Some(&[300][..]));
    assert!(world.runs <= 11, "{} runs", world.runs);
}

#[test]
fn evidence_grows_with_the_runs() {
    let count = |shown, runs| Count { shown, runs };
    assert!(evidence(count(3, 3), count(0, 5), 0.5) >= PROVEN);
    assert!(evidence(count(2, 2), count(0, 2), 0.5) < PROVEN);
    assert!(evidence(count(6, 10), count(0, 10), 0.0) > evidence(count(6, 10), count(2, 10), 0.0));
    assert!(evidence(count(5, 10), count(5, 10), 0.0) <= DISPROVEN);
    assert!(evidence(count(0, 0), count(0, 0), 0.5) <= 1.0);
}

#[test]
fn an_effect_of_the_run_before_is_not_taken_for_a_second_cause() {
    // Some runners start with what failed last time, and then the cause comes too late.
    let mut has_failed = false;
    let verdict = hunt(4, 200, |before| {
        has_failed = !has_failed && before.contains(&2);
        seen(has_failed)
    });
    let causes = causes(&verdict.unwrap()).map(<[usize]>::to_vec);
    assert!(causes.is_none_or(|causes| causes == [2]), "a wrong cause");
}

#[test]
fn tests_that_end_the_run_do_not_use_up_the_limit() {
    // Every third test ends the run unless the first is there, and nothing comes back.
    let mut runs = 0;
    let verdict = hunt(30, 200, |before| {
        runs += 1;
        let ends = before
            .iter()
            .find(|test| **test % 3 == 0 && !before.contains(&0));
        ends.map_or(Seen::Missed, |test| Seen::Blocked(*test))
    });
    assert!(matches!(verdict, Ok(Verdict::Unseen { .. })), "{verdict:?}");
    assert!(runs < 30, "{runs} runs");
}

/// Tests with the same number modulo ten have the same name, and the last ten share the
/// file of the subject. Asking for one of the others runs its namesake there too.
struct Namesakes<F>(F, u32);

impl<F: FnMut(&[usize]) -> bool> Runs for Namesakes<F> {
    type Stop = u32;

    fn run(&mut self, before: &[usize]) -> Result<Seen, u32> {
        self.1 += 1;
        if self.1 > 200 || self.with_tied(before) != before {
            return Err(self.1);
        }
        Ok(seen((self.0)(before)))
    }

    fn with_tied(&self, before: &[usize]) -> Vec<usize> {
        let mut tests = before.to_vec();
        tests.extend(before.iter().map(|test| 90 + test % 10));
        tests.sort_unstable();
        tests.dedup();
        tests
    }
}

fn namesakes(favourite: usize, rule: impl FnMut(&[usize]) -> bool) -> Verdict {
    let mut field = World::new(100, Rule::Chance, 1.0, 0.0, 1).field();
    field.weights[favourite] = 500.0;
    let mut runs = Namesakes(rule, 0);
    let verdict = Hunt::new(&mut runs, field, 200).verdict();
    verdict.unwrap()
}

#[test]
fn a_namesake_that_is_the_cause_is_not_mistaken_for_a_favourite() {
    for favourite in [4, 14, 5] {
        let verdict = namesakes(favourite, |before| before.contains(&94));
        assert_eq!(causes(&verdict), Some(&[94][..]), "{verdict:?}");
    }
}

#[test]
fn a_cause_that_never_runs_without_its_namesake_is_named_with_it() {
    let Verdict::Caused(cause) = namesakes(50, |before| before.contains(&14)) else {
        panic!("not found");
    };
    assert_eq!((cause.tests, cause.tied), (vec![14, 94], vec![94]));
}

#[test]
fn a_whole_file_that_runs_with_its_namesakes_is_still_found() {
    // The file of the subject has the same names as the only other file.
    let rule = |before: &[usize]| before.contains(&81);
    let mut runs = Namesakes(rule, 0);
    let mut field = World::new(100, Rule::Chance, 1.0, 0.0, 1).field();
    field.groups = vec![80..90, 90..100];
    let verdict = Hunt::new(&mut runs, field, 200).verdict().unwrap();
    assert_eq!(causes(&verdict), Some(&[81, 91][..]), "{verdict:?}");
}
