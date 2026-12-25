use std::fs;
use std::io;

use super::words::{with, without_flags, without_words};
use super::{Call, Order, Runner, Workspace, report};
use crate::suite::{Log, Suite, Test};

const PLUGIN: &str = include_str!("assets/testsuspect_pytest.py");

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
}

impl Pytest {
    pub(super) fn new(words: &[String], last: usize) -> Self {
        Self {
            start: words[..=last].to_vec(),
            words: words[last + 1..].to_vec(),
            paths: Vec::new(),
            seed: None,
            is_parallel: false,
        }
    }

    fn call(&self, workspace: &Workspace, added: &[String]) -> Call {
        let plugin = ["-p".into(), "testsuspect_pytest".into()];
        let added = plugin.into_iter().chain(added.iter().cloned());
        let mut search = workspace.directory.clone().into_os_string();
        if let Some(path) = std::env::var_os("PYTHONPATH").filter(|path| !path.is_empty()) {
            search.push(":");
            search.push(path);
        }
        Call {
            words: [&self.start[..], &with(&self.words, added)].concat(),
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
        words = without_flags(&words, &["-x", "--exitfirst", "--maxfail"]);
        if self.is_parallel {
            words.push("-n0".into());
        }
        if let Some(seed) = &self.seed {
            words.push(format!("--randomly-seed={seed}"));
            words.push("--randomly-dont-reorganize".into());
        }
        words.extend(tests.iter().map(|test| test.label.clone()));
        Some([&self.start[..], &words].concat())
    }

    fn learn(&mut self, log: &Log) {
        self.seed.clone_from(&log.seed);
        self.paths.clone_from(&log.paths);
        self.is_parallel = log.is_parallel;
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
