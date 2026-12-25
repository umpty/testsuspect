use std::fs;
use std::io;

use super::words::{inserted, with, without_flags, without_values, without_words};
use super::{Call, Order, Runner, Workspace, report};
use crate::suite::{Log, Suite, Test};

const PLUGIN: &str = include_str!("assets/testsuspect_pytest.py");

const PLUGIN_WORDS: [&str; 2] = ["-p", "testsuspect_pytest"];
/// Options that name files to write, which are about the whole suite.
const REPORTS: [&str; 5] = [
    "--junitxml",
    "--junit-xml",
    "--html",
    "--report-log",
    "--cov-report",
];

/// pytest runs its tests in the order that a plugin gives them.
pub(super) struct Pytest {
    /// The command up to the runner.
    start: Vec<String>,
    /// What follows it.
    words: Vec<String>,
    paths: Vec<String>,
    /// The seed of pytest-randomly.
    seed: Option<String>,
    is_parallel: bool,
    /// The directory that the names of tests start from.
    root: Option<String>,
}

impl Pytest {
    pub(super) fn new(words: &[String], last: usize) -> Self {
        Self {
            start: words[..=last].to_vec(),
            words: words[last + 1..].to_vec(),
            paths: Vec::new(),
            seed: None,
            is_parallel: false,
            root: None,
        }
    }

    fn call(&self, workspace: &Workspace, added: &[String]) -> Call {
        let plugin = PLUGIN_WORDS.map(str::to_owned).into_iter();
        let added = plugin.chain(added.iter().cloned());
        let words = [&self.start[..], &with(&self.words, added)].concat();
        Self::reported(workspace, words)
    }

    fn reported(workspace: &Workspace, words: Vec<String>) -> Call {
        let mut search = workspace.directory.clone().into_os_string();
        if let Some(path) = std::env::var_os("PYTHONPATH").filter(|path| !path.is_empty()) {
            search.push(":");
            search.push(path);
        }
        Call {
            words,
            environment: vec![
                ("PYTHONPATH", search),
                ("TESTSUSPECT_REPORT", workspace.files.report.clone().into()),
            ],
            inputs: Vec::new(),
        }
    }
}

impl Runner for Pytest {
    fn order(&self) -> Order {
        Order::Tests
    }

    fn install(&self, workspace: &Workspace) -> io::Result<()> {
        fs::write(workspace.directory.join("testsuspect_pytest.py"), PLUGIN)
    }

    fn whole(&self, workspace: &Workspace, seed: Option<u32>) -> Call {
        let mut call = self.call(workspace, &[]);
        if let Some(seed) = seed {
            let seed = seed.to_string().into();
            call.environment.push(("TESTSUSPECT_SHUFFLE", seed));
        }
        call
    }

    fn only(&self, workspace: &Workspace, _suite: &Suite, tests: &[&Test]) -> Call {
        let cache = workspace.directory.join("cache");
        let cache = format!("cache_dir={}", cache.display());
        let mut call = self.call(workspace, &["-o".into(), cache]);
        call.environment
            .push(("TESTSUSPECT_TESTS", workspace.tests().into()));
        if let Some(seed) = &self.seed {
            call.environment.push(("TESTSUSPECT_SEED", seed.into()));
        }
        call.inputs.push((workspace.tests(), report::list(tests)));
        call
    }

    fn plain(&self, _suite: &Suite, tests: &[&Test]) -> Option<Vec<String>> {
        let mut words = without_words(&self.words, &self.paths);
        words = without_values(&words, &REPORTS);
        words = without_flags(&words, &["-x", "--exitfirst", "--maxfail"]);
        if self.is_parallel {
            words.push("-n0".into());
        }
        if let Some(seed) = &self.seed {
            words = without_values(&words, &["--randomly-seed"]);
            words = without_flags(&words, &["--randomly-dont-reorganize"]);
            words.push(format!("--randomly-seed={seed}"));
            words.push("--randomly-dont-reorganize".into());
        }
        words.extend(tests.iter().map(|test| match &self.root {
            Some(root) => format!("{root}/{}", test.label),
            None => test.label.clone(),
        }));
        Some([&self.start[..], &words].concat())
    }

    fn reporting(&self, workspace: &Workspace, words: &[String]) -> Call {
        let added = PLUGIN_WORDS.map(str::to_owned);
        let mut call = Self::reported(workspace, inserted(words, self.start.len(), added));
        call.environment.push(("TESTSUSPECT_PART", "1".into()));
        call
    }

    fn learn(&mut self, log: &Log) {
        self.seed.clone_from(&log.seed);
        self.paths.clone_from(&log.paths);
        self.is_parallel = log.is_parallel;
        self.root = log.root.clone().filter(|root| root != ".");
    }

    fn read(&self, workspace: &Workspace) -> io::Result<Log> {
        report::read(&workspace.files.report, |file, name, _| label(file, name))
    }

    fn parse(&self, label: &str) -> Test {
        let (file, name) = label.split_once("::").unwrap_or((label, ""));
        Test {
            file: file.into(),
            name: name.into(),
            label: label.into(),
        }
    }
}

fn label(file: &str, name: &str) -> String {
    if name.is_empty() {
        file.into()
    } else {
        format!("{file}::{name}")
    }
}
