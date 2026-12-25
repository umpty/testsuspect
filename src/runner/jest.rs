use std::fs;
use std::io;

use super::pattern::{escape, shortest};
use super::words::{with, without_flags, without_values, without_words};
use super::{Call, Order, Runner, Workspace, report};
use crate::suite::{Log, Suite, Test};

const REPORTER: &str = include_str!("assets/testsuspect_jest_reporter.cjs");
const SEQUENCER: &str = include_str!("assets/testsuspect_jest_sequencer.cjs");

/// Options with a value that choose tests or that are set here.
const CHOOSING: [&str; 7] = [
    "-t",
    "--testNamePattern",
    "--seed",
    "--testSequencer",
    "--outputFile",
    "--reporters",
    "--coverageReporters",
];
const REPLACED: [&str; 6] = [
    "--bail",
    "-b",
    "--randomize",
    "--coverage",
    "--json",
    "--runTestsByPath",
];

/// Jest takes the order of files from a sequencer. Within a file it has its own.
pub(super) struct Jest {
    /// The command up to the runner.
    start: Vec<String>,
    /// What follows it.
    words: Vec<String>,
    paths: Vec<String>,
    /// The seed of `--randomize`.
    seed: Option<String>,
}

impl Jest {
    pub(super) fn new(words: &[String], last: usize) -> Self {
        Self {
            start: words[..=last].to_vec(),
            words: join_bail(&without_flags(
                &words[last + 1..],
                &["--watch", "--watchAll"],
            )),
            paths: Vec::new(),
            seed: None,
        }
    }

    fn call(&self, workspace: &Workspace, words: &[String], added: Vec<String>) -> Call {
        let reporter = workspace.directory.join("testsuspect_jest_reporter.cjs");
        let mut all = vec![
            "--reporters=default".into(),
            format!("--reporters={}", reporter.display()),
        ];
        all.extend(added);
        Call {
            words: [&self.start[..], &with(words, all)].concat(),
            environment: vec![("TESTSUSPECT_REPORT", workspace.files.report.clone().into())],
            inputs: Vec::new(),
        }
    }

    /// The command without what chooses tests by name or ends the run early.
    fn bare(&self) -> Vec<String> {
        let words = without_values(&self.words, &CHOOSING);
        let words = without_flags(&words, &REPLACED);
        with(&words, self.random())
    }

    fn random(&self) -> Vec<String> {
        self.seed
            .iter()
            .flat_map(|seed| ["--randomize".into(), format!("--seed={seed}")])
            .collect()
    }
}

impl Runner for Jest {
    fn order(&self) -> Order {
        Order::Files
    }

    fn install(&self, workspace: &Workspace) -> io::Result<()> {
        let directory = &workspace.directory;
        fs::write(directory.join("testsuspect_jest_reporter.cjs"), REPORTER)?;
        fs::write(directory.join("testsuspect_jest_sequencer.cjs"), SEQUENCER)
    }

    fn whole(&self, workspace: &Workspace, seed: Option<u32>) -> Call {
        let Some(seed) = seed else {
            return self.call(workspace, &self.words, Vec::new());
        };
        let sequencer = workspace.directory.join("testsuspect_jest_sequencer.cjs");
        let words = without_values(&self.words, &["--seed"]);
        let added = vec![
            "--randomize".into(),
            format!("--seed={seed}"),
            "--runInBand".into(),
            format!("--testSequencer={}", sequencer.display()),
        ];
        let mut call = self.call(workspace, &words, added);
        let seed = seed.to_string().into();
        call.environment.push(("TESTSUSPECT_SHUFFLE", seed));
        call
    }

    fn only(&self, workspace: &Workspace, suite: &Suite, tests: &[&Test]) -> Call {
        let sequencer = workspace.directory.join("testsuspect_jest_sequencer.cjs");
        let mut added = vec![
            "--runInBand".into(),
            "--bail=0".into(),
            "--coverage=false".into(),
            format!("--testSequencer={}", sequencer.display()),
        ];
        added.extend(names(suite, tests, escape));
        let mut call = self.call(workspace, &self.bare(), added);
        call.environment
            .push(("TESTSUSPECT_TESTS", workspace.tests().into()));
        call.inputs.push((workspace.tests(), report::list(tests)));
        call
    }

    fn plain(&self, suite: &Suite, tests: &[&Test]) -> Option<Vec<String>> {
        let chosen = suite.choose(tests);
        let [file] = &chosen[..] else {
            return None;
        };
        let mut words = without_words(&self.bare(), &self.paths);
        // Without this the name of a file is a pattern that can match others, or nothing.
        words.push("--runTestsByPath".into());
        words.push(file.file.into());
        words.extend(names(suite, tests, escape));
        Some([&self.start[..], &words].concat())
    }

    fn reporting(&self, workspace: &Workspace, words: &[String]) -> Call {
        self.call(workspace, &words[self.start.len()..], Vec::new())
    }

    fn shared_name(&self, test: &Test) -> Option<String> {
        Some(test.name.clone())
    }

    fn learn(&mut self, log: &Log) {
        self.seed.clone_from(&log.seed);
        self.paths.clone_from(&log.paths);
    }

    fn read(&self, workspace: &Workspace) -> io::Result<Log> {
        report::read(&workspace.files.report, |file, name, _| label(file, name))
    }

    fn parse(&self, label: &str) -> Test {
        parse(label)
    }
}

/// Writes `--bail 3` as one word, so that the number does not count as a path.
fn join_bail(words: &[String]) -> Vec<String> {
    let mut joined: Vec<String> = Vec::new();
    for word in words {
        match joined.last_mut() {
            Some(last)
                if matches!(last.as_str(), "--bail" | "-b") && word.parse::<u32>().is_ok() =>
            {
                *last = format!("--bail={word}");
            }
            _ => joined.push(word.clone()),
        }
    }
    joined
}

/// The option that chooses tests by name, when not all of the files are wanted.
pub(super) fn names(
    suite: &Suite,
    tests: &[&Test],
    pattern: impl Fn(&str) -> String,
) -> Vec<String> {
    let chosen = suite.choose(tests);
    if chosen.iter().all(|file| file.is_whole) {
        return Vec::new();
    }
    let wanted: Vec<String> = tests.iter().map(|test| pattern(&test.name)).collect();
    let others = suite.others(&chosen);
    let mut rest: Vec<String> = others.iter().map(|test| pattern(&test.name)).collect();
    rest.retain(|name| !wanted.contains(name));
    vec!["-t".into(), shortest(&wanted, &rest)]
}

pub(super) fn label(file: &str, name: &str) -> String {
    format!("{file} > {name}")
}

pub(super) fn parse(label: &str) -> Test {
    let (file, name) = label.split_once(" > ").unwrap_or((label, ""));
    Test {
        file: file.into(),
        name: name.into(),
        label: label.into(),
    }
}
