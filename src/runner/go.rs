use std::fs;
use std::io;

use serde::Deserialize;

use super::pattern::{any_of, escape};
use super::words::inserted;
use super::{Call, Order, Runner, Workspace};
use crate::process::Signs;
use crate::suite::{Log, Outcome, Suite, Test};

/// Options of `go test` that may be followed by a value.
const VALUES: [&str; 43] = [
    "C",
    "asmflags",
    "bench",
    "benchtime",
    "blockprofile",
    "blockprofilerate",
    "buildmode",
    "compiler",
    "count",
    "covermode",
    "coverpkg",
    "coverprofile",
    "cpu",
    "cpuprofile",
    "exec",
    "fuzz",
    "fuzzminimizetime",
    "fuzztime",
    "gccgoflags",
    "gcflags",
    "installsuffix",
    "ldflags",
    "list",
    "memprofile",
    "memprofilerate",
    "mod",
    "modfile",
    "mutexprofile",
    "mutexprofilefraction",
    "o",
    "outputdir",
    "overlay",
    "p",
    "parallel",
    "pgo",
    "pkgdir",
    "run",
    "shuffle",
    "skip",
    "tags",
    "timeout",
    "toolexec",
    "trace",
];
/// What chooses tests, ends early, writes files, or is set here.
const REPLACED: [&str; 21] = [
    "blockprofile",
    "mutexprofile",
    "trace",
    "outputdir",
    "run",
    "skip",
    "bench",
    "count",
    "json",
    "v",
    "failfast",
    "shuffle",
    "parallel",
    "cover",
    "covermode",
    "coverpkg",
    "coverprofile",
    "cpuprofile",
    "memprofile",
    "o",
    "list",
];

/// Go runs the tests of a package in the order of the source, or in the order that a
/// seed gives. A pattern chooses from it and keeps the order.
pub(super) struct Go {
    start: Vec<String>,
    options: Vec<String>,
    packages: Vec<String>,
    /// From `-args` on.
    rest: Vec<String>,
    seed: Option<String>,
}

impl Go {
    pub(super) fn new(words: &[String], last: usize) -> Self {
        let mut go = Self {
            start: words[..=last].to_vec(),
            options: Vec::new(),
            packages: Vec::new(),
            rest: Vec::new(),
            seed: None,
        };
        let mut words = words.iter().skip(last + 1).cloned();
        while let Some(word) = words.next() {
            let name = word.trim_start_matches('-');
            if name.len() == word.len() {
                go.packages.push(word);
            } else if name == "args" {
                go.rest.push(word);
                go.rest.extend(words.by_ref());
            } else if VALUES.contains(&name)
                && let Some(value) = words.next()
            {
                go.options.push(format!("-{name}={value}"));
            } else {
                go.options.push(format!("-{name}"));
            }
        }
        go
    }

    fn words(&self, options: &[String], packages: &[String]) -> Vec<String> {
        [&self.start, options, packages, &self.rest].concat()
    }

    fn chosen(&self, tests: &[&Test], added: &[&str]) -> Vec<String> {
        let mut options = self.options.clone();
        options.retain(|option| {
            let name = option.trim_start_matches('-');
            !REPLACED.contains(&name.split_once('=').map_or(name, |(name, _)| name))
        });
        options.extend(added.iter().map(ToString::to_string));
        options.push("-count=1".into());
        if let Some(seed) = &self.seed {
            options.push(format!("-shuffle={seed}"));
        }
        let names: Vec<String> = tests.iter().map(|test| escape(&test.name)).collect();
        options.push(format!("-run={}", any_of(&names)));
        let package = tests
            .first()
            .map_or_else(String::new, |test| test.file.clone());
        self.words(&options, &[package])
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Event {
    action: String,
    #[serde(default)]
    package: String,
    #[serde(default)]
    test: String,
    #[serde(default)]
    output: String,
}

impl Runner for Go {
    fn order(&self) -> Order {
        Order::Fixed
    }

    fn whole(&self, _workspace: &Workspace, seed: Option<u32>) -> Call {
        let mut options = self.options.clone();
        options.retain(|option| !matches!(option.as_str(), "-json" | "-v" | "-v=true"));
        options.push("-json".into());
        if let Some(seed) = seed {
            options.retain(|option| !option.starts_with("-shuffle="));
            options.push(format!("-shuffle={seed}"));
        }
        // A result from the cache says nothing.
        if !options.iter().any(|option| option.starts_with("-count=")) {
            options.push("-count=1".into());
        }
        Call {
            words: self.words(&options, &self.packages),
            ..Call::default()
        }
    }

    fn only(&self, _workspace: &Workspace, _suite: &Suite, tests: &[&Test]) -> Call {
        Call {
            words: self.chosen(tests, &["-json", "-parallel=1"]),
            ..Call::default()
        }
    }

    fn plain(&self, _suite: &Suite, tests: &[&Test]) -> Option<Vec<String>> {
        Some(self.chosen(tests, &[]))
    }

    fn reporting(&self, _workspace: &Workspace, words: &[String]) -> Call {
        Call {
            words: inserted(words, self.start.len(), ["-json".to_owned()]),
            ..Call::default()
        }
    }

    fn signs(&self) -> Signs {
        Signs::Output(&[
            r#""Action":"run""#,
            r#""Action":"pass""#,
            r#""Action":"fail""#,
            r#""Action":"skip""#,
        ])
    }

    fn learn(&mut self, log: &Log) {
        self.seed.clone_from(&log.seed);
    }

    /// Only tests of the same program share a run.
    fn reaches(&self, earlier: &Test, later: &Test) -> bool {
        earlier.file == later.file
    }

    fn read(&self, workspace: &Workspace) -> io::Result<Log> {
        let output = fs::read(&workspace.files.stdout)?;
        Ok(read(&String::from_utf8_lossy(&output)))
    }

    fn readable(&self, output: String) -> String {
        output
            .lines()
            .map(|line| {
                serde_json::from_str::<Event>(line)
                    .map_or_else(|_| format!("{line}\n"), |event| event.output)
            })
            .collect()
    }

    fn parse(&self, label: &str) -> Test {
        let (package, name) = label.split_once(' ').unwrap_or(("", label));
        test(package, name)
    }
}

fn test(package: &str, name: &str) -> Test {
    Test {
        file: package.into(),
        name: name.into(),
        label: format!("{package} {name}"),
    }
}

/// Reads the events of `go test -json`. Subtests count for the test they are in.
fn read(output: &str) -> Log {
    let mut log = Log::default();
    let mut said = String::new();
    let mut build = String::new();
    for event in output.lines() {
        let Ok(event) = serde_json::from_str::<Event>(event) else {
            continue;
        };
        let name = event.test.split('/').next().unwrap_or_default();
        if name.is_empty() {
            if event.action == "build-output" {
                build += &event.output;
            }
            if let Some(seed) = event.output.strip_prefix("-test.shuffle ") {
                log.seed = Some(seed.trim().to_owned());
            }
            continue;
        }
        let test = test(&event.package, name);
        let is_whole = name.len() == event.test.len();
        match event.action.as_str() {
            "run" if is_whole => {
                said.clear();
                log.start(test, "");
            }
            "cont" if is_whole => log.resume(test, ""),
            "output" => {
                let line = event.output.trim();
                if !["===", "---"].iter().any(|mark| line.starts_with(mark)) && said.len() < 2000 {
                    said += &event.output;
                }
            }
            "pass" if is_whole => log.end(test, "", Outcome::Passed, None),
            "fail" if is_whole => {
                log.end(test, "", Outcome::Failed, Some(said.trim().to_owned()));
            }
            // A parallel test waits after a pause until the others are done.
            "pause" | "skip" if is_whole => log.skip(test),
            _ => {}
        }
    }
    if !build.is_empty() {
        log.problems.push(build);
    }
    log
}
