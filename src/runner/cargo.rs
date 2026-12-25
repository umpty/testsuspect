use std::collections::HashMap;
use std::fs;
use std::io;
use std::process::Command;

use serde::Deserialize;

use super::{Call, Order, Runner, Workspace};
use crate::process::Signs;
use crate::suite::{Log, Outcome, Suite, Test};

/// Options of `cargo test` that are followed by a value.
const VALUES: [&str; 20] = [
    "-p",
    "--package",
    "--exclude",
    "--test",
    "--bin",
    "--example",
    "--bench",
    "-F",
    "--features",
    "-j",
    "--jobs",
    "--target",
    "--target-dir",
    "--manifest-path",
    "--profile",
    "--color",
    "--message-format",
    "--config",
    "-Z",
    "--lockfile-path",
];
/// Options of the test program that are followed by a value.
const PROGRAM_VALUES: [&str; 8] = [
    "--skip",
    "--test-threads",
    "--color",
    "--format",
    "--logfile",
    "--shuffle-seed",
    "-Z",
    "--report-time",
];

/// `cargo test` runs the tests of a program by name, at the same time or one by one.
/// Another order cannot be asked for.
pub(super) struct Cargo {
    start: Vec<String>,
    options: Vec<String>,
    names: Vec<String>,
    program: Vec<String>,
    /// The options that choose one test program, by its path.
    targets: HashMap<String, Vec<String>>,
}

impl Cargo {
    pub(super) fn new(words: &[String], last: usize) -> Self {
        let mut cargo = Self {
            start: words[..=last].to_vec(),
            options: Vec::new(),
            names: Vec::new(),
            program: Vec::new(),
            targets: HashMap::new(),
        };
        let mut words = words.iter().skip(last + 1).cloned();
        while let Some(word) = words.next() {
            if word == "--" {
                cargo.program.extend(words.by_ref());
            } else if VALUES.contains(&word.as_str()) {
                cargo.options.push(word);
                cargo.options.extend(words.next());
            } else if word.starts_with('-') {
                cargo.options.push(word);
            } else {
                cargo.names.push(word);
            }
        }
        cargo
    }

    fn is_parallel(&self) -> bool {
        let words = self.program.iter().flat_map(|word| word.split('='));
        let words: Vec<&str> = words.collect();
        let is_one_by_one = words.windows(2).any(|pair| pair == ["--test-threads", "1"])
            || std::env::var_os("RUST_TEST_THREADS").is_some_and(|threads| threads == "1");
        !is_one_by_one
    }

    /// The options of the test program that stay when tests are chosen by name.
    fn program_options(&self) -> Vec<String> {
        let mut kept = Vec::new();
        let mut words = self.program.iter();
        while let Some(word) = words.next() {
            let name = word.split_once('=').map_or(word.as_str(), |(name, _)| name);
            if PROGRAM_VALUES.contains(&name) {
                if name.len() == word.len() {
                    words.next();
                }
            } else if matches!(name, "--ignored" | "--include-ignored") {
                kept.push(word.clone());
            }
        }
        kept
    }

    fn chosen(&self, tests: &[&Test]) -> Vec<String> {
        let mut words = self.start.clone();
        // Which packages and targets is told by the target, how to build them is not.
        let mut options = self.options.iter().peekable();
        while let Some(option) = options.next() {
            let name = option
                .split_once('=')
                .map_or(option.as_str(), |(name, _)| name);
            let is_target = matches!(
                name,
                "-p" | "--package"
                    | "--workspace"
                    | "--all"
                    | "--exclude"
                    | "--lib"
                    | "--bins"
                    | "--bin"
                    | "--tests"
                    | "--test"
                    | "--examples"
                    | "--example"
                    | "--benches"
                    | "--bench"
                    | "--all-targets"
                    | "--doc"
                    | "--no-fail-fast"
            );
            let value = VALUES
                .contains(&option.as_str())
                .then(|| options.next())
                .flatten();
            if !is_target {
                words.push(option.clone());
                words.extend(value.cloned());
            }
        }
        if let Some(target) = tests.first().and_then(|test| self.targets.get(&test.file)) {
            words.extend_from_slice(target);
        }
        words.push("--".into());
        words.extend(self.program_options());
        words.push("--test-threads=1".into());
        words.push("--exact".into());
        words.extend(tests.iter().map(|test| test.name.clone()));
        words
    }
}

#[derive(Deserialize)]
struct Artifact {
    #[serde(default)]
    package_id: String,
    executable: Option<String>,
    target: Option<Target>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
    name: String,
}

impl Runner for Cargo {
    fn order(&self) -> Order {
        Order::Fixed
    }

    fn joins_output(&self) -> bool {
        true
    }

    fn whole(&self, _workspace: &Workspace, _seed: Option<u32>) -> Call {
        let mut words = [&self.start[..], &self.options[..]].concat();
        if !words.iter().any(|word| word == "--no-fail-fast") {
            words.push("--no-fail-fast".into());
        }
        words.extend_from_slice(&self.names);
        words.push("--".into());
        let program = self.program.iter();
        words.extend(
            program
                .filter(|word| !matches!(word.as_str(), "--nocapture" | "--no-capture" | "-q"))
                .cloned(),
        );
        Call {
            words,
            ..Call::default()
        }
    }

    fn can_shuffle(&self) -> bool {
        false
    }

    fn only(&self, _workspace: &Workspace, _suite: &Suite, tests: &[&Test]) -> Call {
        Call {
            words: self.chosen(tests),
            ..Call::default()
        }
    }

    fn plain(&self, _suite: &Suite, tests: &[&Test]) -> Option<Vec<String>> {
        Some(self.chosen(tests))
    }

    fn reporting(&self, _workspace: &Workspace, words: &[String]) -> Call {
        Call {
            words: words.to_vec(),
            ..Call::default()
        }
    }

    fn signs(&self) -> Signs {
        Signs::Output(&[" ... ", "Running "])
    }

    /// Asks cargo which options choose each test program.
    fn learn(&mut self, _log: &Log) {
        let mut command = Command::new(&self.start[0]);
        command
            .args(&self.start[1..])
            .args(&self.options)
            .args(["--no-run", "--message-format=json"]);
        // Without an answer all programs run, and the names still choose the tests.
        let Ok(output) = command.output() else {
            return;
        };
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let Ok(Artifact {
                package_id,
                executable: Some(program),
                target: Some(target),
            }) = serde_json::from_str(line)
            else {
                continue;
            };
            let mut options = vec!["-p".into(), package(&package_id)];
            match target.kind.first().map(String::as_str) {
                Some(kind @ ("bin" | "test" | "example" | "bench")) => {
                    options.push(format!("--{kind}"));
                    options.push(target.name);
                }
                _ => options.push("--lib".into()),
            }
            self.targets.insert(program, options);
        }
        let directory = std::env::current_dir().unwrap_or_default();
        let targets = std::mem::take(&mut self.targets);
        self.targets = targets
            .into_iter()
            .map(|(program, options)| {
                let path = std::path::Path::new(&program);
                let path = path.strip_prefix(&directory).unwrap_or(path);
                (path.display().to_string(), options)
            })
            .collect();
    }

    /// Only tests of the same program share a run.
    fn reaches(&self, earlier: &Test, later: &Test) -> bool {
        earlier.file == later.file
    }

    fn read(&self, workspace: &Workspace) -> io::Result<Log> {
        let output = fs::read(&workspace.files.stdout)?;
        let mut log = read(&String::from_utf8_lossy(&output));
        log.is_parallel = self.is_parallel();
        Ok(log)
    }

    fn parse(&self, label: &str) -> Test {
        let (program, name) = label.split_once(' ').unwrap_or(("", label));
        Test {
            file: program.into(),
            name: name.into(),
            label: label.into(),
        }
    }
}

/// The name of a package from its identifier, such as `path+file:///a/b#c@0.1.0` or
/// `path+file:///a/b#0.1.0`.
fn package(id: &str) -> String {
    let (source, version) = id.rsplit_once('#').unwrap_or(("", id));
    match version.split_once('@') {
        Some((name, _)) => name.into(),
        None => source.rsplit('/').next().unwrap_or(source).into(),
    }
}

/// Reads what the test programs print. The name of a test comes before it runs, and
/// how it ended after that, on the same line unless the test wrote something itself.
fn read(output: &str) -> Log {
    let mut log = Log::default();
    let mut program = String::new();
    let mut running: Option<Test> = None;
    let mut told: Option<(Test, String)> = None;
    let mut is_doc = false;
    let test = |program: &str, name: &str| {
        let stem = program.rsplit('/').next().unwrap_or(program);
        let stem = stem.rsplit_once('-').map_or(stem, |(stem, _)| stem);
        Test {
            file: program.into(),
            name: name.into(),
            label: format!("{stem} {name}"),
        }
    };
    let mut failures: HashMap<String, String> = HashMap::new();
    for line in output.lines() {
        if is_doc && !line.trim_start().starts_with("Running ") {
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("Running ") && line.starts_with(' ') && trimmed.ends_with(')') {
            let path = trimmed.rsplit_once('(').map_or("", |(_, path)| path);
            path.trim_end_matches(')').clone_into(&mut program);
            (running, is_doc) = (None, false);
        } else if trimmed.starts_with("Doc-tests ") {
            is_doc = true;
        } else if let Some(name) = line
            .strip_prefix("---- ")
            .and_then(|line| line.strip_suffix(" stdout ----"))
        {
            let before = told.replace((test(&program, name), String::new()));
            failures.extend(before.map(|(test, text)| (test.label, text.trim().to_owned())));
        } else if let Some((test, text)) = &mut told {
            if line == "failures:" {
                failures.insert(test.label.clone(), text.trim().to_owned());
                told = None;
            } else if !line.starts_with("note: run with") && text.len() < 2000 {
                text.push_str(line);
                text.push('\n');
            }
        } else {
            let mut rest = line;
            if let Some(started) = line.strip_prefix("test ")
                && let Some((name, end)) = started.split_once(" ... ")
            {
                let name = name.trim_end_matches(" - should panic");
                let started = test(&program, name);
                log.start(started.clone(), "");
                running = Some(started);
                rest = end;
            }
            let Some(test) = running.clone() else {
                continue;
            };
            let end = rest.trim_end();
            if end.ends_with("ok") {
                log.end(test, "", Outcome::Passed, None);
            } else if end.ends_with("FAILED") {
                log.end(test, "", Outcome::Failed, None);
            } else if end.contains("ignored") {
                log.skip(test);
            } else {
                continue;
            }
            running = None;
        }
    }
    if let Some((test, text)) = told {
        failures.insert(test.label.clone(), text.trim().to_owned());
    }
    for entry in &mut log.entries {
        entry.message = failures.remove(&entry.test.label);
    }
    if log.entries.is_empty() {
        log.problems.extend(first_error(output));
    }
    log
}

/// The first error of the compiler, with the lines that belong to it.
pub(super) fn first_error(output: &str) -> Option<String> {
    let lines = output
        .lines()
        .skip_while(|line| !line.starts_with("error"))
        .take_while(|line| !line.trim().is_empty());
    let error = lines.collect::<Vec<_>>().join("\n");
    (!error.is_empty()).then_some(error)
}
