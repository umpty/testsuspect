//! The inspection with a runner that this program knows.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::{Finding, Inspection, Setting, came};
use crate::hunt::{Count, Field, Hunt, Runs, Seen, Verdict, number};
use crate::lab::{Lab, Notice, Stop, unfinished};
use crate::process::{End, Failure, describe};
use crate::report::{plural, printable};
use crate::runner::{Call, Order, Runner};
use crate::suite::{Entry, Log, Outcome, Suite, Test, by_file, groups};

/// How often the command to print is tried until it shows the outcome, when that did
/// not show in every run, and when it did.
const TRIES: u32 = 6;
const CERTAIN_TRIES: u32 = 2;

/// How often a run is done in all when the runner does not keep the order, as with the
/// parallel tests of Go.
const ORDER_TRIES: u32 = 3;

const PROBLEM_LINES: usize = 20;
/// How many tests are named when the search is stopped.
const NAMED: usize = 5;

/// Which tests to explain and how.
#[derive(Debug, Clone, Default)]
pub struct Choice {
    /// Tests by label or by a part of it. All that fail when empty.
    pub tests: Vec<String>,
    /// How many random orders to try when nothing fails.
    pub shuffles: u32,
    pub most_runs: u32,
    /// What starts this program with the same runner and command, for tests that the
    /// runner cannot run in order by itself.
    pub again: (Vec<String>, Vec<String>),
}

/// Runs the suite and explains the chosen tests. `found` gets each finding at once, and
/// tells whether to go on.
pub fn inspect(
    lab: &mut Lab<'_>,
    runner: &mut dyn Runner,
    choice: &Choice,
    mut found: impl FnMut(&Finding, Setting) -> bool,
) -> Result<Inspection, Stop> {
    runner.install(&lab.workspace).map_err(|error| Stop::File {
        path: lab.workspace.directory.clone(),
        error,
    })?;
    let mut inspection = Inspection::default();
    let has_names = !choice.tests.is_empty();
    let usual = first(lab, runner, None, has_names)?;
    let mut log = usual.clone();
    if !has_names {
        for seed in 1..=choice.shuffles {
            if log.entries.iter().any(fails) {
                break;
            }
            log = first(lab, runner, Some(seed), has_names)?;
            inspection.seed = log.entries.iter().any(fails).then_some(seed);
        }
    }
    runner.learn(&log);
    inspection.tests = log.entries.len();
    inspection.setting = Setting {
        is_parallel: log.is_parallel,
        has_reset: lab.has_reset(),
    };
    if log.is_parallel {
        // One test after the other there are longer waits between them.
        lab.wait_longer();
    }
    let subjects = subjects(&log, &choice.tests).map_err(|message| Stop::Runner {
        message,
        output: String::new(),
    })?;
    let mut known: HashSet<String> = HashSet::new();
    for subject in subjects {
        let runs = lab.runs();
        let budget = Budget {
            begun: runs,
            most: choice.most_runs,
        };
        let mut finding = explain(lab, runner, &log, &subject, &known, choice, budget)?;
        let usually = usual.find(&subject.test);
        if inspection.seed.is_some()
            && matches!(finding.verdict, Verdict::Always(_))
            && let Some(usually) = usually.filter(|entry| !fails(entry))
        {
            // It fails alone and in a random order, so in the usual one it gets help.
            runner.learn(&usual);
            finding = explain(lab, runner, &usual, usually, &known, choice, budget)?;
            runner.learn(&log);
        }
        let is_fine = finding.outcome == Outcome::Passed;
        if is_fine
            && matches!(finding.verdict, Verdict::Always(_))
            && let Some(log) = after_all(lab, runner, &log, &subject)?
            && let Some(last) = log.entries.last()
        {
            finding = explain(lab, runner, &log, last, &known, choice, budget)?;
        }
        finding.runs = lab.runs() - runs;
        known.extend(finding.causes.iter().cloned());
        let goes_on = found(&finding, inspection.setting);
        inspection.findings.push(finding);
        if !goes_on {
            break;
        }
    }
    inspection.runs = lab.runs();
    Ok(inspection)
}

/// Runs a test that passes alone and in the usual order after all others, also after
/// those that come later. Returns that order when the test fails in it.
fn after_all(
    lab: &mut Lab<'_>,
    runner: &dyn Runner,
    log: &Log,
    subject: &Entry,
) -> Result<Option<Log>, Stop> {
    let place = |entry: &Entry| entry.test == subject.test;
    let mut entries = log.entries.clone();
    by_file(&mut entries);
    let Some(own) = entries.iter().position(place) else {
        return Ok(None);
    };
    let late = entries.split_off(own + 1);
    let is_near = |entry: &Entry| entry.test.file == subject.test.file;
    let is_possible = |entry: &Entry| match runner.order() {
        Order::Tests => true,
        Order::Files => !is_near(entry),
        Order::Fixed => false,
    };
    let late: Vec<Entry> = late.into_iter().filter(is_possible).collect();
    if late.is_empty() {
        return Ok(None);
    }
    let first = entries.iter().position(is_near).unwrap_or(own);
    let near = entries.split_off(first);
    entries.extend(late);
    entries.extend(near);
    let suite = Suite::new(log);
    let tests: Vec<&Test> = entries.iter().map(|entry| &entry.test).collect();
    let call = runner.only(&lab.workspace, &suite, &tests);
    let what = format!("{} after all others", subject.test);
    let ran = run(lab, runner, &call, &what, |log| {
        came(log.find(&subject.test).and_then(|entry| entry.outcome)).to_owned()
    })?;
    let last = ran
        .find(&subject.test)
        .filter(|entry| fails(entry))
        .cloned();
    Ok(last.map(|last| {
        entries.pop();
        entries.push(last);
        let mut log = Log::default();
        log.entries = entries;
        log
    }))
}

fn fails(entry: &Entry) -> bool {
    entry.outcome.is_some_and(Outcome::is_failure)
}

/// Runs the command of the user, or its tests in a random order.
/// When the runner fails and no test does, that is an error, unless tests were named.
fn first(
    lab: &mut Lab<'_>,
    runner: &dyn Runner,
    seed: Option<u32>,
    has_names: bool,
) -> Result<Log, Stop> {
    let what = seed.map_or_else(
        || "the whole suite".to_owned(),
        |seed| format!("the whole suite in random order {seed}"),
    );
    let call = runner.whole(&lab.workspace, seed);
    let log = run(lab, runner, &call, &what, |log| {
        let failed = log.entries.iter().filter(|entry| fails(entry)).count();
        format!("{failed} of {} failed", log.entries.len())
    })?;
    if log.entries.is_empty() {
        let message = "the command ran no tests that it reported".to_owned();
        return Err(log.problems.first().map_or_else(
            || broken(lab, runner, message),
            |problem| broken_by("no test ran", problem),
        ));
    }
    let has_failure = log.entries.iter().any(fails);
    if let Some(problem) = log.problems.first() {
        if !has_failure {
            return Err(broken_by("the suite is broken", problem));
        }
        let problem = printable(problem.lines().next().unwrap_or_default());
        let note = format!("not only tests fail: {problem}");
        (lab.notify)(Notice::Note(&note));
    }
    if let Some(failure) = log.failure.as_ref().filter(|_| !has_failure) {
        let tests = plural(log.entries.len(), "test");
        let message = format!("the command failed with {failure}, but none of its {tests} did");
        if !has_names {
            return Err(broken(lab, runner, message));
        }
        (lab.notify)(Notice::Note(&message));
    }
    Ok(log)
}

/// A failure outside of the tests, with the start of what the runner says about it.
fn broken_by(what: &str, problem: &str) -> Stop {
    let lines = problem.lines().map(printable);
    let mut lines = lines.filter(|line| !line.trim().is_empty());
    let first = lines.next().unwrap_or_default();
    let mut message = format!("{what}: {first}");
    for line in lines.take(PROBLEM_LINES) {
        message += "\n  ";
        message += &line;
    }
    Stop::plain(message)
}

/// A failure of the runner, with the end of what it wrote.
fn broken(lab: &Lab<'_>, runner: &dyn Runner, message: String) -> Stop {
    Stop::Runner {
        message,
        output: runner.readable(lab.output()),
    }
}

fn run(
    lab: &mut Lab<'_>,
    runner: &dyn Runner,
    call: &Call,
    what: &str,
    came: impl FnOnce(&Log) -> String,
) -> Result<Log, Stop> {
    let mut ran = lab.run(call, what)?;
    let mut log = read(lab, runner)?;
    if ran.end == End::Stalled && log.entries.is_empty() {
        // Not a test that hangs, but a runner that is slow to start.
        lab.wait_longer();
        ran = lab.run(call, what)?;
        log = read(lab, runner)?;
        if ran.end == End::Stalled && log.entries.is_empty() {
            let message = "no test started in time. --timeout gives the command more".to_owned();
            return Err(broken(lab, runner, message));
        }
    }
    log.settle(unfinished(&ran));
    if let End::Exited(status) = ran.end
        && !status.success()
    {
        log.failure = Some(describe(status));
    }
    let is_hung = |entry: &Entry| entry.outcome == Some(Outcome::Hung);
    if ran.end == End::Stalled && !log.entries.iter().any(is_hung) {
        let problem = "the run hung, and the runner did not tell in which test";
        log.problems.push(problem.into());
    }
    lab.report(what, &came(&log), &ran);
    Ok(log)
}

fn read(lab: &Lab<'_>, runner: &dyn Runner) -> Result<Log, Stop> {
    runner.read(&lab.workspace).map_err(|error| Stop::File {
        path: lab.workspace.files.report.clone(),
        error,
    })
}

/// The tests to explain: the ones that failed, or the ones that were named.
fn subjects(log: &Log, names: &[String]) -> Result<Vec<Entry>, String> {
    if names.is_empty() {
        return Ok(log
            .entries
            .iter()
            .filter(|entry| fails(entry))
            .cloned()
            .collect());
    }
    let mut subjects = Vec::new();
    for name in names {
        let exact = log.entries.iter().find(|entry| entry.test.label == *name);
        let mut partial = log
            .entries
            .iter()
            .filter(|entry| entry.test.label.contains(name.as_str()));
        let subject = match (exact, partial.next(), partial.next()) {
            (Some(entry), ..) | (None, Some(entry), None) => entry,
            (None, None, _) => return Err(format!("no test that ran has {name} in its name")),
            (None, Some(first), Some(second)) => {
                let others = partial.count();
                let more = if others > 0 {
                    format!(" and {others} more")
                } else {
                    String::new()
                };
                return Err(format!(
                    "{name} is in the name of several tests: {}, {}{more}",
                    first.test, second.test
                ));
            }
        };
        subjects.push(subject.clone());
    }
    Ok(subjects)
}

fn explain(
    lab: &mut Lab<'_>,
    runner: &mut dyn Runner,
    log: &Log,
    subject: &Entry,
    known: &HashSet<String>,
    choice: &Choice,
    budget: Budget,
) -> Result<Finding, Stop> {
    let target = subject.outcome.unwrap_or(Outcome::Failed);
    let before = before(lab, runner, log, subject)?;
    let tests: Vec<&Test> = before.iter().map(|entry| &entry.test).collect();
    let field = Field {
        groups: groups(&tests),
        weights: weights(&before, subject, known),
    };
    let suite = Suite::new(log);
    let runner_names = |test: &Test| runner.shared_name(test);
    let namesakes = Namesakes::new(runner_names, &tests, &subject.test);
    let mut bench = Bench {
        lab,
        runner,
        suite: &suite,
        before: &tests,
        subject: &subject.test,
        target,
        message: subject.message.clone(),
        strays: HashMap::new(),
        namesakes,
    };
    let most = budget.left(bench.lab).saturating_sub(CERTAIN_TRIES);
    let mut hunt = Hunt::new(&mut bench, field, most);
    let verdict = match hunt.verdict() {
        Ok(verdict) => verdict,
        Err(stop) => {
            let smallest = hunt.smallest().map(<[usize]>::to_vec);
            if let Some(smallest) = smallest
                && matches!(stop, Stop::Process(Failure::Interrupted(_)))
            {
                let names = smallest.iter().take(NAMED);
                let names: Vec<&str> = names.map(|test| tests[*test].label.as_str()).collect();
                let more = if smallest.len() > NAMED { ", ..." } else { "" };
                let note = format!(
                    "stopped. So far {} {} after {}: {}{more}",
                    subject.test,
                    came(Some(target)),
                    plural(smallest.len(), "test"),
                    names.join(", ")
                );
                (bench.lab.notify)(Notice::Note(&printable(&note)));
            }
            return Err(stop);
        }
    };
    let name = |test: &usize| tests[*test].label.clone();
    let unsure = hunt.unsure();
    let left_out = hunt.left_out().map(|test| name(&test)).collect();
    let mut finding = Finding {
        test: subject.test.label.clone(),
        outcome: target,
        message: bench.message.clone(),
        verdict: verdict.clone(),
        causes: Vec::new(),
        files: Vec::new(),
        tied: Vec::new(),
        strays: Vec::new(),
        left_out,
        command: None,
        tried: Count::default(),
        runs: 0,
    };
    if let Verdict::Caused(cause) = &verdict {
        let strays = bench.strays.remove(&cause.tests).unwrap_or_default();
        finding.strays = strays.into_iter().collect();
    }
    if !finding.strays.is_empty() {
        finding.verdict = unsure;
    }
    let shown: Vec<usize> = match &finding.verdict {
        Verdict::Caused(cause) => cause.tests.clone(),
        Verdict::Unsure {
            smallest: Some(tests),
            ..
        } => tests.clone(),
        Verdict::Always(_) | Verdict::Random { .. } if target.is_failure() => Vec::new(),
        _ => return Ok(finding),
    };
    if let Verdict::Caused(cause) = &finding.verdict {
        finding.causes = shown.iter().map(name).collect();
        finding.tied = cause.tied.iter().map(name).collect();
        let files = cause.whole.iter().map(|test| tests[*test].file.clone());
        finding.files = files.collect();
    }
    bench.command(&shown, &choice.again, budget, &mut finding)?;
    Ok(finding)
}

/// The tests that run before the subject when they run one after the other.
fn before(
    lab: &mut Lab<'_>,
    runner: &dyn Runner,
    log: &Log,
    subject: &Entry,
) -> Result<Vec<Entry>, Stop> {
    if log.is_parallel && runner.order() != Order::Fixed && fails(subject) {
        return Ok(beside(log, subject));
    }
    let mut entries = log.entries.clone();
    match runner.order() {
        Order::Fixed => {
            entries.retain(|entry| runner.reaches(&entry.test, &subject.test));
            if log.is_parallel {
                let suite = Suite::new(log);
                let tests: Vec<&Test> = entries.iter().map(|entry| &entry.test).collect();
                let call = runner.only(&lab.workspace, &suite, &tests);
                let what = "the whole suite, one test after the other";
                entries = run(lab, runner, &call, what, |log| {
                    let same = log.find(&subject.test).and_then(|entry| entry.outcome);
                    format!("{} {}", subject.test, came(same))
                })?
                .entries;
            }
        }
        Order::Files => by_file(&mut entries),
        Order::Tests if log.is_parallel => by_file(&mut entries),
        Order::Tests => {}
    }
    let end = entries
        .iter()
        .position(|entry| entry.test == subject.test)
        .unwrap_or(entries.len());
    entries.truncate(end);
    Ok(entries)
}

/// The tests that a parallel run can have run before the end of the subject, with those
/// of its file last. One that started later counts, unless it had to wait for the subject.
fn beside(log: &Log, subject: &Entry) -> Vec<Entry> {
    let mut is_later = false;
    let mut entries = log.entries.clone();
    entries.retain(|entry| {
        let is_subject = entry.test == subject.test;
        is_later |= is_subject;
        !(is_subject || is_later && entry.worker == subject.worker)
    });
    by_file(&mut entries);
    entries.sort_by_key(|entry| entry.test.file == subject.test.file);
    entries
}

/// Tests that shared a file or a process with the subject are together as likely as
/// all others, and so are tests that are the cause for another subject.
fn weights(before: &[Entry], subject: &Entry, known: &HashSet<String>) -> Vec<f64> {
    let is_near = |entry: &Entry| {
        entry.test.file == subject.test.file
            || (!subject.worker.is_empty() && entry.worker == subject.worker)
    };
    let all = number(before.len());
    let near = number(before.iter().filter(|entry| is_near(entry)).count());
    before
        .iter()
        .map(|entry| {
            let mut weight = 1.0;
            if is_near(entry) && near < all / 2.0 {
                weight += all / near;
            }
            if known.contains(&entry.test.label) {
                weight += all;
            }
            weight
        })
        .collect()
}

/// Runs one subject after chosen tests.
struct Bench<'a, 'b> {
    lab: &'a mut Lab<'b>,
    runner: &'a mut dyn Runner,
    suite: &'a Suite,
    before: &'a [&'a Test],
    subject: &'a Test,
    target: Outcome,
    message: Option<String>,
    strays: HashMap<Vec<usize>, BTreeSet<String>>,
    namesakes: Namesakes,
}

/// How many runs one test may take.
#[derive(Debug, Clone, Copy)]
struct Budget {
    begun: u32,
    most: u32,
}

impl Budget {
    fn left(self, lab: &Lab<'_>) -> u32 {
        self.most.saturating_sub(lab.runs() - self.begun)
    }
}

/// Which tests a runner cannot tell apart, by numbers for the files and the names of the
/// tests before the subject, and of the subject last. Empty when it can.
struct Namesakes(Vec<(usize, usize)>);

impl Namesakes {
    fn new(name: impl Fn(&Test) -> Option<String>, before: &[&Test], subject: &Test) -> Self {
        let mut files: HashMap<&str, usize> = HashMap::new();
        let mut names: HashMap<String, usize> = HashMap::new();
        let tests = before.iter().copied().chain([subject]);
        let numbers = tests.map(|test| {
            let next = files.len();
            let file = *files.entry(&test.file).or_insert(next);
            let next = names.len();
            Some((file, *names.entry(name(test)?).or_insert(next)))
        });
        Self(numbers.collect::<Option<_>>().unwrap_or_default())
    }

    /// Adds the tests that have a wanted name in a wanted file.
    fn with_tied(&self, before: &[usize]) -> Vec<usize> {
        let Some((subject, tests)) = self.0.split_last() else {
            return before.to_vec();
        };
        let wanted = || before.iter().map(|test| &tests[*test]).chain([subject]);
        let files: HashSet<usize> = wanted().map(|(file, _)| *file).collect();
        let names: HashSet<usize> = wanted().map(|(_, name)| *name).collect();
        let is_wanted =
            |(file, name): &(usize, usize)| files.contains(file) && names.contains(name);
        (0..tests.len())
            .filter(|test| is_wanted(&tests[*test]))
            .collect()
    }
}

impl Runs for Bench<'_, '_> {
    type Stop = Stop;

    fn with_tied(&self, before: &[usize]) -> Vec<usize> {
        self.namesakes.with_tied(before)
    }

    fn run(&mut self, before: &[usize]) -> Result<Seen, Stop> {
        let mut tests: Vec<&Test> = before.iter().map(|test| self.before[*test]).collect();
        tests.push(self.subject);
        let call = self.runner.only(&self.lab.workspace, self.suite, &tests);
        let what = match before.len() {
            0 => format!("{} alone", self.subject),
            1 => format!("{} after 1 test", self.subject),
            count => format!("{} after {count} tests", self.subject),
        };
        let chosen: HashSet<(&str, &str)> = tests
            .iter()
            .map(|test| (test.file.as_str(), test.name.as_str()))
            .collect();
        let is_chosen = |entry: &&Entry| chosen.contains(&(&*entry.test.file, &*entry.test.name));
        let mut tries = 0;
        let (log, place) = loop {
            let log = run(self.lab, self.runner, &call, &what, |log| {
                came(log.find(self.subject).and_then(|entry| entry.outcome)).to_owned()
            })?;
            let place = log
                .entries
                .iter()
                .position(|entry| entry.test == *self.subject);
            let Some(place) = place else {
                return self.blocked(before, &log);
            };
            let Some(late) = log.entries[place + 1..].iter().find(is_chosen) else {
                break (log, place);
            };
            tries += 1;
            if tries == ORDER_TRIES {
                let message = format!(
                    "the runner did not keep the order: {} ran after {}",
                    late.test, self.subject
                );
                return Err(broken(self.lab, self.runner, message));
            }
        };
        let strays = log.entries[..place]
            .iter()
            .filter(|entry| !is_chosen(entry))
            .filter(|entry| self.runner.reaches(&entry.test, self.subject))
            .map(|entry| entry.test.label.clone());
        self.strays
            .entry(before.to_vec())
            .or_default()
            .extend(strays);
        let entry = &log.entries[place];
        if entry.outcome == Some(self.target) {
            if entry.message.is_some() {
                self.message.clone_from(&entry.message);
            }
            return Ok(Seen::Shown);
        }
        Ok(Seen::Missed)
    }
}

impl Bench<'_, '_> {
    /// Tells which test kept the subject from running: the one the run ended in, or
    /// else the last that failed, because some settings end a run there.
    fn blocked(&self, before: &[usize], log: &Log) -> Result<Seen, Stop> {
        let last = log.entries.last().filter(|entry| fails(entry));
        let test = last.and_then(|entry| {
            let is_it = |test: &&usize| *self.before[**test] == entry.test;
            before.iter().find(is_it)
        });
        test.map_or_else(
            || {
                let message = format!("the runner ended before it ran {}", self.subject);
                Err(broken(self.lab, self.runner, message))
            },
            |test| Ok(Seen::Blocked(*test)),
        )
    }

    /// Finds a command that shows the outcome, and tries it as it is.
    fn command(
        &mut self,
        before: &[usize],
        (start, end): &(Vec<String>, Vec<String>),
        budget: Budget,
        finding: &mut Finding,
    ) -> Result<(), Stop> {
        let mut tests: Vec<&Test> = before.iter().map(|test| self.before[*test]).collect();
        tests.push(self.subject);
        let mut again = start.clone();
        for test in &tests {
            again.extend(["--test".into(), test.label.clone()]);
        }
        again.extend_from_slice(end);
        let Some(words) = self.runner.plain(self.suite, &tests) else {
            finding.command = Some(again);
            return Ok(());
        };
        let call = self.runner.reporting(&self.lab.workspace, &words);
        let what = "the command to show it";
        let is_certain = match &finding.verdict {
            Verdict::Caused(cause) => cause.with.shown == cause.with.runs,
            Verdict::Always(_) => true,
            _ => false,
        };
        let tries = if is_certain { CERTAIN_TRIES } else { TRIES };
        let shows = |log: &Log| {
            let ran = |test: &&Test| log.find(test).is_some();
            let subject = log.find(self.subject);
            tests.iter().all(ran) && subject.is_some_and(|entry| entry.outcome == Some(self.target))
        };
        while finding.tried.runs < tries && budget.left(self.lab) > 0 {
            let ran = run(self.lab, self.runner, &call, what, |log| {
                let came = if shows(log) {
                    "shows it"
                } else {
                    "does not show it"
                };
                came.to_owned()
            });
            let is_shown = match ran {
                Ok(log) => shows(&log),
                // The runner cannot do anything with this command.
                Err(Stop::Runner { .. } | Stop::File { .. }) => false,
                Err(stop) => return Err(stop),
            };
            finding.tried.runs += 1;
            finding.tried.shown += u32::from(is_shown);
            if is_shown {
                finding.command = Some(words);
                return Ok(());
            }
        }
        if self.runner.order() != Order::Fixed {
            finding.command = Some(again);
        }
        Ok(())
    }
}
