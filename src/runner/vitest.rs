use std::fs;
use std::io;

use super::jest::{label, names, parse};
use super::pattern::escape;
use super::words::{with, without_flags, without_values, without_words};
use super::{Call, Order, Runner, Workspace, report};
use crate::suite::{Log, Suite, Test};

const REPORTER: &str = include_str!("assets/testsuspect_vitest.mjs");

/// Options with a value that choose tests or that are set here. Vitest refuses an option
/// that is given twice.
const CHOOSING: [&str; 7] = [
    "--reporter",
    "--outputFile",
    "-t",
    "--testNamePattern",
    "--bail",
    "--retry",
    "--sequence.seed",
];
const REPLACED: [&str; 7] = [
    "--coverage",
    "--coverage.enabled",
    "--run",
    "--no-file-parallelism",
    "--file-parallelism",
    "--no-fileParallelism",
    "--fileParallelism",
];
const SHUFFLING: [&str; 3] = [
    "--sequence.shuffle",
    "--sequence.shuffle.files",
    "--sequence.shuffle.tests",
];

/// Vitest takes the order of files from a sequencer. Within a file it has its own.
pub(super) struct Vitest {
    /// The command up to the runner.
    start: Vec<String>,
    /// What follows it.
    words: Vec<String>,
    paths: Vec<String>,
    /// The seed of `sequence.shuffle`.
    seed: Option<String>,
    version: Option<String>,
}

impl Vitest {
    pub(super) fn new(words: &[String], last: usize) -> Self {
        Self {
            start: words[..=last].to_vec(),
            words: without_flags(&words[last + 1..], &["--watch", "-w"]),
            paths: Vec::new(),
            seed: None,
            version: None,
        }
    }

    fn call(&self, workspace: &Workspace, words: &[String], added: Vec<String>) -> Call {
        let reporter = workspace.directory.join("testsuspect_vitest.mjs");
        let mut all = vec![
            "--run".into(),
            "--reporter=default".into(),
            format!("--reporter={}", reporter.display()),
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
        without_flags(&without_flags(&words, &REPLACED), &SHUFFLING)
    }

    /// The options for the order of the tests within a file.
    fn random(&self) -> Vec<String> {
        self.seed
            .iter()
            .flat_map(|seed| {
                [
                    "--sequence.shuffle.tests".into(),
                    format!("--sequence.seed={seed}"),
                ]
            })
            .collect()
    }

    /// The parts of a name are joined by a space for a pattern up to version 4, and as
    /// they are shown from version 5 on.
    fn pattern(&self, name: &str) -> String {
        let major = self
            .version
            .as_deref()
            .and_then(|version| version.split('.').next());
        match major.and_then(|major| major.parse::<u32>().ok()) {
            Some(..5) => escape(&name.replace(" > ", " ")),
            Some(_) => escape(name),
            None => name
                .split(" > ")
                .map(escape)
                .collect::<Vec<_>>()
                .join(" (?:> )?"),
        }
    }
}

impl Runner for Vitest {
    fn order(&self) -> Order {
        Order::Files
    }

    fn install(&self, workspace: &Workspace) -> io::Result<()> {
        fs::write(workspace.directory.join("testsuspect_vitest.mjs"), REPORTER)
    }

    fn whole(&self, workspace: &Workspace, seed: Option<u32>) -> Call {
        let Some(seed) = seed else {
            return self.call(
                workspace,
                &without_flags(&self.words, &["--run"]),
                Vec::new(),
            );
        };
        let words = self.bare();
        let added = vec![
            "--no-file-parallelism".into(),
            "--sequence.shuffle.files".into(),
            "--sequence.shuffle.tests".into(),
            format!("--sequence.seed={seed}"),
        ];
        self.call(workspace, &words, added)
    }

    fn only(&self, workspace: &Workspace, suite: &Suite, tests: &[&Test]) -> Call {
        let mut added = vec![
            "--no-file-parallelism".into(),
            "--bail=0".into(),
            "--retry=0".into(),
            "--coverage.enabled=false".into(),
        ];
        added.extend(self.random());
        added.extend(names(suite, tests, |name| self.pattern(name)));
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
        words.push(file.file.into());
        words.extend(self.random());
        words.extend(names(suite, tests, |name| self.pattern(name)));
        Some([&self.start[..], &words].concat())
    }

    fn reporting(&self, workspace: &Workspace, words: &[String]) -> Call {
        let words = without_flags(&words[self.start.len()..], &["--run"]);
        self.call(workspace, &words, Vec::new())
    }

    fn shared_name(&self, test: &Test) -> Option<String> {
        Some(self.pattern(&test.name))
    }

    fn learn(&mut self, log: &Log) {
        self.seed.clone_from(&log.seed);
        self.version.clone_from(&log.version);
        self.paths.clone_from(&log.paths);
    }

    fn read(&self, workspace: &Workspace) -> io::Result<Log> {
        report::read(&workspace.files.report, |file, name, _| label(file, name))
    }

    fn parse(&self, label: &str) -> Test {
        parse(label)
    }
}
