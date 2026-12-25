//! What differs between test runners: how tests are chosen, whether their order can
//! be forced, and how the results are read.

mod cargo;
mod custom;
mod go;
mod jest;
pub(crate) mod junit;
mod maven;
mod nextest;
mod pattern;
mod phpunit;
mod pytest;
mod report;
mod rspec;
#[cfg(test)]
mod tests;
mod vitest;
mod words;

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use clap::ValueEnum;

use crate::process::{Files, Signs};
use crate::suite::{Log, Suite, Test};
pub use custom::{Custom, Template};

/// How far a runner lets others decide about the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Any order of tests.
    Tests,
    /// Any order of files. Within a file the order is that of the file.
    Files,
    /// The runner decides. Only which tests run can be chosen.
    Fixed,
}

/// A command with what it needs to report.
#[derive(Debug, Clone, Default)]
pub struct Call {
    pub words: Vec<String>,
    pub environment: Vec<(&'static str, OsString)>,
    /// Files to write before the command runs.
    pub inputs: Vec<(PathBuf, String)>,
}

/// The files of a run, in a directory that is gone afterwards.
#[derive(Debug, Clone)]
pub struct Workspace {
    pub directory: PathBuf,
    pub files: Files,
}

impl Workspace {
    pub fn new(directory: &Path, joins_output: bool) -> Self {
        let stdout = directory.join("stdout");
        let stderr = if joins_output {
            stdout.clone()
        } else {
            directory.join("stderr")
        };
        Self {
            files: Files {
                stdout,
                stderr,
                report: directory.join("report"),
            },
            directory: directory.to_path_buf(),
        }
    }

    fn tests(&self) -> PathBuf {
        self.directory.join("tests")
    }
}

pub trait Runner {
    fn order(&self) -> Order;

    /// Whether the report needs standard output and error in one file.
    fn joins_output(&self) -> bool {
        false
    }

    /// Prepares what the reports need, once.
    fn install(&self, _workspace: &Workspace) -> io::Result<()> {
        Ok(())
    }

    /// The command as the user gave it, with a report. With a seed, in a random
    /// order that the seed gives.
    fn whole(&self, workspace: &Workspace, seed: Option<u32>) -> Call;

    /// Whether `whole` takes a seed.
    fn can_shuffle(&self) -> bool {
        true
    }

    /// Runs these tests only, one after the other, with a report.
    fn only(&self, workspace: &Workspace, suite: &Suite, tests: &[&Test]) -> Call;

    /// A command that runs these tests in this order without any help from here,
    /// when the runner has one.
    fn plain(&self, suite: &Suite, tests: &[&Test]) -> Option<Vec<String>>;

    /// The words of such a command with a report. Nothing else changes.
    fn reporting(&self, workspace: &Workspace, words: &[String]) -> Call;

    /// How this runner is told to run a test, when that is the same for tests of the same
    /// name in other files. They cannot be told apart in one run.
    fn shared_name(&self, _test: &Test) -> Option<String> {
        None
    }

    /// What tells during a run that a test started or ended.
    fn signs(&self) -> Signs {
        Signs::Report
    }

    /// Takes over what the first run tells, such as the seed that was drawn.
    fn learn(&mut self, _log: &Log) {}

    /// Whether one test can run before the other in the same run, for a runner with a
    /// fixed order.
    fn reaches(&self, _earlier: &Test, _later: &Test) -> bool {
        true
    }

    /// Reads what a run reported.
    fn read(&self, workspace: &Workspace) -> io::Result<Log>;

    /// The output of a run as a person would see it.
    fn readable(&self, output: String) -> String {
        output
    }

    /// Reads a label back into a test.
    fn parse(&self, label: &str) -> Test;
}

/// A test runner that this program knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Kind {
    Pytest,
    Jest,
    Vitest,
    Phpunit,
    Pest,
    Rspec,
    Go,
    Cargo,
    Nextest,
    Maven,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pytest => "pytest",
            Self::Jest => "Jest",
            Self::Vitest => "Vitest",
            Self::Phpunit => "PHPUnit",
            Self::Pest => "Pest",
            Self::Rspec => "RSpec",
            Self::Go => "go test",
            Self::Cargo => "cargo test",
            Self::Nextest => "cargo nextest",
            Self::Maven => "Maven",
        }
    }

    /// Finds the runner that a command starts, and the place of its last word.
    pub fn detect(words: &[String]) -> Option<(Self, usize)> {
        let stems: Vec<&str> = words
            .iter()
            .map(|word| {
                let name = word.rsplit('/').next().unwrap_or(word);
                name.split_once('.').map_or(name, |(stem, _)| stem)
            })
            .collect();
        stems.iter().enumerate().find_map(|(place, stem)| {
            let kind = match *stem {
                "pytest" | "py" if words[place] != "py" => Self::Pytest,
                "jest" => Self::Jest,
                "vitest" => Self::Vitest,
                "phpunit" => Self::Phpunit,
                "pest" => Self::Pest,
                "rspec" => Self::Rspec,
                "mvn" | "mvnw" | "mvnd" => Self::Maven,
                "go" if stems.get(place + 1) == Some(&"test") => {
                    return Some((Self::Go, place + 1));
                }
                "cargo" => return Self::detect_cargo(words, place),
                _ => return None,
            };
            Some((kind, place))
        })
    }

    fn detect_cargo(words: &[String], cargo: usize) -> Option<(Self, usize)> {
        let command = (cargo + 1..words.len()).find(|place| {
            let word = &words[*place];
            !word.starts_with('-') && !word.starts_with('+')
        })?;
        match words[command].as_str() {
            "test" | "t" => Some((Self::Cargo, command)),
            "nextest" => {
                let next = words.get(command + 1).map(String::as_str);
                let has_command = matches!(next, Some("run" | "r"));
                has_command.then_some((Self::Nextest, command + 1))
            }
            _ => None,
        }
    }

    /// The runner for a command. `last` is the place of the word that starts it.
    pub fn runner(self, words: &[String], last: usize) -> Box<dyn Runner> {
        match self {
            Self::Pytest => Box::new(pytest::Pytest::new(words, last)),
            Self::Jest => Box::new(jest::Jest::new(words, last)),
            Self::Vitest => Box::new(vitest::Vitest::new(words, last)),
            Self::Phpunit => Box::new(phpunit::Phpunit::new(words, last, phpunit::Naming::Methods)),
            Self::Pest => Box::new(phpunit::Phpunit::new(
                words,
                last,
                phpunit::Naming::Descriptions,
            )),
            Self::Rspec => Box::new(rspec::Rspec::new(words, last)),
            Self::Go => Box::new(go::Go::new(words, last)),
            Self::Cargo => Box::new(cargo::Cargo::new(words, last)),
            Self::Nextest => Box::new(nextest::Nextest::new(words, last)),
            Self::Maven => Box::new(maven::Maven::new(words)),
        }
    }
}
