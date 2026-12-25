use std::collections::HashMap;
use std::fs;
use std::io;

use serde::Deserialize;

use super::cargo::first_error;
use super::words::{without_flags, without_values};
use super::{Call, Order, Runner, Workspace};
use crate::process::Signs;
use crate::suite::{Log, Outcome, Suite, Test};

/// Options that are followed by a value and stay.
const VALUES: [&str; 22] = [
    "-p",
    "--package",
    "--exclude",
    "--test",
    "--bin",
    "--example",
    "--bench",
    "-F",
    "--features",
    "--build-jobs",
    "--target",
    "--target-dir",
    "--manifest-path",
    "--cargo-profile",
    "--color",
    "--config",
    "-Z",
    "-P",
    "--profile",
    "--config-file",
    "--tool-config-file",
    "--run-ignored",
];

/// nextest runs every test in a process of its own, by program and name. Tests can
/// only disturb each other outside of the process.
pub(super) struct Nextest {
    words: Vec<String>,
    names: Vec<String>,
}

impl Nextest {
    pub(super) fn new(words: &[String], last: usize) -> Self {
        let mut kept: Vec<String> = words[..=last].to_vec();
        let mut names = Vec::new();
        let mut words = words.iter().skip(last + 1).cloned();
        while let Some(word) = words.next() {
            if word == "--" {
                names.push(word);
                names.extend(words.by_ref());
            } else if word.starts_with('-') {
                let is_followed = VALUES.contains(&word.as_str())
                    || matches!(
                        word.as_str(),
                        "-E" | "--filterset" | "-j" | "--test-threads" | "--retries" | "--max-fail"
                    );
                kept.push(word);
                if is_followed {
                    kept.extend(words.next());
                }
            } else {
                names.push(word);
            }
        }
        Self { words: kept, names }
    }

    fn chosen(&self, tests: &[&Test]) -> Vec<String> {
        let words = without_values(
            &self.words,
            &[
                "-E",
                "--filterset",
                "--filter-expr",
                "-j",
                "--test-threads",
                "--jobs",
                "--retries",
                "--max-fail",
                "--partition",
            ],
        );
        let mut words = without_flags(&words, &["--fail-fast", "--no-fail-fast", "--no-capture"]);
        words.extend([
            "--no-fail-fast".into(),
            "--test-threads=1".into(),
            "--retries=0".into(),
        ]);
        let tests: Vec<String> = tests
            .iter()
            .map(|test| format!("binary_id(={}) & test(={})", test.file, test.name))
            .collect();
        words.push("-E".into());
        words.push(tests.join(" | "));
        words
    }

    fn call(mut words: Vec<String>) -> Call {
        let end = words.iter().position(|word| word == "--");
        let format = ["--message-format".into(), "libtest-json-plus".into()];
        words.splice(end.map_or(words.len()..words.len(), |end| end..end), format);
        Call {
            words,
            environment: vec![("NEXTEST_EXPERIMENTAL_LIBTEST_JSON", "1".into())],
            inputs: Vec::new(),
        }
    }
}

impl Runner for Nextest {
    fn order(&self) -> Order {
        Order::Fixed
    }

    fn whole(&self, _workspace: &Workspace, _seed: Option<u32>) -> Call {
        let mut words = self.words.clone();
        if !words.iter().any(|word| word.contains("fail-fast")) {
            words.push("--no-fail-fast".into());
        }
        words.extend_from_slice(&self.names);
        Self::call(words)
    }

    fn can_shuffle(&self) -> bool {
        false
    }

    fn only(&self, _workspace: &Workspace, _suite: &Suite, tests: &[&Test]) -> Call {
        Self::call(self.chosen(tests))
    }

    fn plain(&self, _suite: &Suite, tests: &[&Test]) -> Option<Vec<String>> {
        Some(self.chosen(tests))
    }

    fn reporting(&self, _workspace: &Workspace, words: &[String]) -> Call {
        Self::call(words.to_vec())
    }

    fn signs(&self) -> Signs {
        Signs::Output(&[r#""type":"test""#])
    }

    fn read(&self, workspace: &Workspace) -> io::Result<Log> {
        let output = fs::read(&workspace.files.stdout)?;
        let mut log = read(&String::from_utf8_lossy(&output));
        let is_one = |pair: &[String]| {
            matches!(pair[0].as_str(), "-j" | "--test-threads" | "--jobs") && pair[1] == "1"
        };
        let joined = ["-j1", "--test-threads=1", "--jobs=1"];
        log.is_parallel = !self.words.windows(2).any(is_one)
            && !self
                .words
                .iter()
                .any(|word| joined.contains(&word.as_str()));
        if log.entries.is_empty() {
            let output = fs::read(&workspace.files.stderr)?;
            let output = String::from_utf8_lossy(&output);
            log.problems.extend(first_error(&output));
        }
        Ok(log)
    }

    fn parse(&self, label: &str) -> Test {
        let (program, name) = label.split_once(' ').unwrap_or(("", label));
        test(program, name)
    }
}

fn test(program: &str, name: &str) -> Test {
    Test {
        file: program.into(),
        name: name.into(),
        label: format!("{program} {name}"),
    }
}

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "event")]
    kind: String,
    name: Option<String>,
    stdout: Option<String>,
    nextest: Option<Program>,
}

#[derive(Deserialize)]
struct Program {
    #[serde(rename = "crate")]
    package: String,
    test_binary: String,
    kind: String,
}

impl Program {
    /// The identifier that filters use.
    fn id(&self) -> String {
        let Self {
            package,
            test_binary,
            kind,
        } = self;
        match kind.as_str() {
            "test" => format!("{package}::{test_binary}"),
            "bin" | "example" | "bench" => format!("{package}::{kind}/{test_binary}"),
            _ => package.clone(),
        }
    }
}

fn read(output: &str) -> Log {
    let mut log = Log::default();
    let mut programs: HashMap<String, String> = HashMap::new();
    for line in output.lines() {
        let Ok(event) = serde_json::from_str::<Event>(line) else {
            continue;
        };
        if let Some(program) = event.nextest {
            let name = format!("{}::{}", program.package, program.test_binary);
            let id = program.id();
            if event.kind != "started" {
                // An ignored test starts, and only the end of its program tells.
                log.skip_open(&id);
            }
            programs.insert(name, id);
            continue;
        }
        let Some((program, name)) = event.name.as_deref().and_then(|name| name.split_once('$'))
        else {
            continue;
        };
        // A second try has its number after the name.
        let name = name.split_once('#').map_or(name, |(name, _)| name);
        let program = programs.get(program).map_or(program, String::as_str);
        let test = test(program, name);
        match event.kind.as_str() {
            "started" => log.start(test, ""),
            "ok" => log.end(test, "", Outcome::Passed, None),
            "failed" => log.end(test, "", Outcome::Failed, event.stdout),
            "ignored" => log.skip(test),
            _ => {}
        }
    }
    log
}
