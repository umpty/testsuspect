use std::collections::HashSet;
use std::fmt::Write;
use std::fs;
use std::io;

use super::pattern::{escape, shortest};
use super::words::{with, without_flags, without_values};
use super::{Call, Order, Runner, Workspace};
use crate::suite::{Log, Outcome, Suite, Test};

/// How the filter of the runner names a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Naming {
    /// By the method, as `PHPUnit` does.
    Methods,
    /// By the description, as Pest does. The report has the method that Pest made
    /// from it, with underscores for most characters.
    Descriptions,
}

/// `PHPUnit` and Pest keep the order of the whole suite when a filter chooses from it.
/// Another order of the same tests cannot be asked for.
pub(super) struct Phpunit {
    /// The command up to the runner.
    start: Vec<String>,
    /// What follows it.
    words: Vec<String>,
    naming: Naming,
    seed: Option<u32>,
}

const PEST_CLASS: &str = "P\\";
const PEST_METHOD: &str = "__pest_evaluable_";

/// Options with a value that are set here, or that name files to write about the whole
/// suite.
const REPLACED: [&str; 17] = [
    "--filter",
    "--log-junit",
    "--log-otr",
    "--log-teamcity",
    "--log-events-text",
    "--log-events-verbose-text",
    "--testdox-html",
    "--testdox-text",
    "--testdox-xml",
    "--coverage-clover",
    "--coverage-openclover",
    "--coverage-cobertura",
    "--coverage-crap4j",
    "--coverage-html",
    "--coverage-php",
    "--coverage-xml",
    "--coverage-jsonl",
];

impl Phpunit {
    pub(super) fn new(words: &[String], last: usize, naming: Naming) -> Self {
        let (start, words) = words.split_at(last + 1);
        let words = match naming {
            Naming::Methods => words.to_vec(),
            Naming::Descriptions => without_flags(words, &["--parallel", "-p"]),
        };
        Self {
            start: start.to_vec(),
            words,
            naming,
            seed: None,
        }
    }

    fn call(&self, workspace: &Workspace, words: &[String], added: Vec<String>) -> Call {
        let mut all = vec![
            "--log-teamcity".into(),
            workspace.files.report.display().to_string(),
        ];
        all.extend(added);
        Call {
            words: [&self.start[..], &with(words, all)].concat(),
            ..Call::default()
        }
    }

    /// The command without what chooses tests by name or ends the run early.
    fn bare(&self) -> Vec<String> {
        let mut words = without_values(&self.words, &REPLACED);
        if self.seed.is_some() {
            words = without_values(&words, &["--order-by", "--random-order-seed"]);
            words = without_flags(&words, &["--random-order"]);
        }
        without_flags(
            &words,
            &[
                "--stop-on-defect",
                "--stop-on-error",
                "--stop-on-failure",
                "--stop-on-warning",
                "--stop-on-risky",
                "--bail",
            ],
        )
    }

    fn filter(&self, suite: &Suite, tests: &[&Test]) -> String {
        let chosen = suite.choose(tests);
        let mut wanted = Vec::new();
        for class in &chosen {
            if class.is_whole {
                wanted.push(format!("{}::.*", self.class(class.file)));
            } else {
                let names = class.names.iter();
                wanted.extend(names.map(|name| self.pattern(class.file, name)));
            }
        }
        let others = suite.others(&chosen);
        let mut rest: Vec<String> = others
            .iter()
            .map(|test| self.pattern(&test.file, &test.name))
            .collect();
        let chosen: HashSet<&str> = chosen.iter().map(|class| class.file).collect();
        let mut classes: Vec<&str> = suite.tests.iter().map(|test| &*test.file).collect();
        classes.dedup();
        classes.retain(|class| !chosen.contains(class));
        rest.extend(
            classes
                .iter()
                .map(|class| format!("{}::.*", self.class(class))),
        );
        format!("/{}/s", shortest(&wanted, &rest))
    }

    fn class(&self, class: &str) -> String {
        match self.naming {
            Naming::Methods => escape(class),
            Naming::Descriptions => escape(class.strip_prefix(PEST_CLASS).unwrap_or(class)),
        }
    }

    fn pattern(&self, class: &str, name: &str) -> String {
        let method = match name.strip_prefix(PEST_METHOD) {
            Some(method) if self.naming == Naming::Descriptions => description(method),
            _ => escape(name),
        };
        format!("{}::{method}", self.class(class))
    }

    fn label(&self, class: &str, name: &str) -> String {
        match name.strip_prefix(PEST_METHOD) {
            Some(method) if self.naming == Naming::Descriptions => {
                let class = class.strip_prefix(PEST_CLASS).unwrap_or(class);
                format!("{class}::{}", method.replace('_', " ").trim())
            }
            _ => format!("{class}::{name}"),
        }
    }
}

/// A pattern for the description that Pest made this method from. An underscore
/// stands for itself when doubled, and otherwise for any other character.
fn description(method: &str) -> String {
    let (method, data) = method
        .find(" with data set ")
        .map_or((method, ""), |place| method.split_at(place));
    let mut pattern = String::new();
    let mut rest = method;
    while let Some(place) = rest.find('_') {
        pattern += &escape(&rest[..place]);
        rest = &rest[place..];
        let count = rest.len() - rest.trim_start_matches('_').len();
        rest = &rest[count..];
        pattern.push('.');
        if count > 1 {
            // Writing to a string cannot fail.
            let _ = write!(pattern, "{{{},{count}}}", count.div_ceil(2));
        }
    }
    pattern + &escape(rest) + &escape(data)
}

impl Runner for Phpunit {
    fn order(&self) -> Order {
        Order::Fixed
    }

    fn whole(&self, workspace: &Workspace, seed: Option<u32>) -> Call {
        self.call(workspace, &self.words, random(seed))
    }

    fn only(&self, workspace: &Workspace, suite: &Suite, tests: &[&Test]) -> Call {
        let mut added = vec!["--filter".into(), self.filter(suite, tests)];
        added.push("--do-not-cache-result".into());
        added.push("--no-coverage".into());
        added.push("--no-logging".into());
        added.extend(random(self.seed));
        self.call(workspace, &self.bare(), added)
    }

    fn plain(&self, suite: &Suite, tests: &[&Test]) -> Option<Vec<String>> {
        let mut added = vec!["--filter".into(), self.filter(suite, tests)];
        added.extend(random(self.seed));
        Some([&self.start[..], &with(&self.bare(), added)].concat())
    }

    fn reporting(&self, workspace: &Workspace, words: &[String]) -> Call {
        self.call(workspace, &words[self.start.len()..], Vec::new())
    }

    fn learn(&mut self, log: &Log) {
        self.seed = log.seed.as_ref().and_then(|seed| seed.parse().ok());
    }

    fn read(&self, workspace: &Workspace) -> io::Result<Log> {
        let report = fs::read(&workspace.files.report)?;
        let mut log = self.log(&String::from_utf8_lossy(&report));
        let output = fs::read(&workspace.files.stdout)?;
        log.seed = String::from_utf8_lossy(&output).lines().find_map(|line| {
            let seed = line.trim().strip_prefix("Random Seed:")?;
            Some(seed.trim().to_owned())
        });
        Ok(log)
    }

    fn parse(&self, label: &str) -> Test {
        let (class, name) = label.split_once("::").unwrap_or((label, ""));
        Test {
            file: class.into(),
            name: name.into(),
            label: label.into(),
        }
    }
}

fn random(seed: Option<u32>) -> Vec<String> {
    seed.map_or_else(Vec::new, |seed| {
        vec![
            "--order-by=random".into(),
            format!("--random-order-seed={seed}"),
        ]
    })
}

impl Phpunit {
    /// Reads the messages that `PHPUnit` writes for `TeamCity` as the tests run.
    fn log(&self, report: &str) -> Log {
        let mut log = Log::default();
        let mut running: Option<Test> = None;
        for line in report.lines() {
            let Some(message) = line
                .strip_prefix("##teamcity[")
                .and_then(|line| line.strip_suffix(']'))
            else {
                continue;
            };
            let kind = message.split(' ').next().unwrap_or_default();
            match kind {
                "testStarted" => {
                    running = attribute(message, "locationHint").and_then(|hint| self.test(&hint));
                    if let Some(test) = &running {
                        log.start(test.clone(), "");
                    }
                }
                "testFailed" => {
                    if let Some(test) = &running {
                        let message = attribute(message, "message");
                        log.end(test.clone(), "", Outcome::Failed, message);
                    }
                }
                "testIgnored" => {
                    if let Some(test) = &running {
                        log.skip(test.clone());
                    }
                }
                "testFinished" => {
                    if let Some(test) = running.take()
                        && !log.is_skipped(&test)
                    {
                        log.end(test, "", Outcome::Passed, None);
                    }
                }
                _ => {}
            }
        }
        log
    }

    fn test(&self, hint: &str) -> Option<Test> {
        let place = hint.find("::\\")?;
        let (class, name) = hint[place + 3..].split_once("::")?;
        Some(Test {
            label: self.label(class, name),
            file: class.into(),
            name: name.into(),
        })
    }
}

/// Reads one attribute of a message for `TeamCity`, where `|` escapes.
fn attribute(message: &str, name: &str) -> Option<String> {
    let start = message.find(&format!(" {name}='"))? + name.len() + 3;
    let mut value = String::new();
    let mut characters = message[start..].chars();
    loop {
        match characters.next()? {
            '\'' => return Some(value),
            '|' => match characters.next()? {
                'n' => value.push('\n'),
                'r' => value.push('\r'),
                'x' => value.push('\u{85}'),
                'l' => value.push('\u{2028}'),
                'p' => value.push('\u{2029}'),
                '0' => {
                    let code: String = characters.by_ref().take(5).skip(1).collect();
                    let code = u32::from_str_radix(&code, 16).ok();
                    value.push(code.and_then(char::from_u32).unwrap_or('?'));
                }
                other => value.push(other),
            },
            other => value.push(other),
        }
    }
}
