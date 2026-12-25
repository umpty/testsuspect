use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::words::without_values;
use super::{Call, Order, Runner, Workspace, junit};
use crate::process::Signs;
use crate::suite::{Log, Suite, Test};

const REPORTS: &str = "surefire-reports";
/// How deep modules may lie in each other.
const DEEPEST: usize = 8;

/// Maven runs the classes of a module in the order that Surefire finds them, and a
/// pattern chooses classes and methods from it. The reports are written class by class.
pub(super) struct Maven {
    words: Vec<String>,
}

/// Between the module and the class. Two modules can have a class of the same name.
const MODULE: char = ':';

impl Maven {
    pub(super) fn new(words: &[String]) -> Self {
        let mut words = words.to_vec();
        words.retain(|word| !word.starts_with("-Dtest="));
        Self { words }
    }

    fn chosen(&self, suite: &Suite, tests: &[&Test]) -> Vec<String> {
        let chosen = suite.choose(tests);
        let classes: Vec<String> = chosen
            .iter()
            .map(|chosen| {
                let (_, class) = split(chosen.file);
                let names = chosen.names.join("+");
                if chosen.is_whole || names.is_empty() {
                    class.to_owned()
                } else {
                    format!("{class}#{names}")
                }
            })
            .collect();
        let module = tests.first().map_or("", |test| split(&test.file).0);
        let mut words = self.words.clone();
        if !module.is_empty() {
            words = without_values(&words, &["-pl", "--projects"]);
            words.extend(["-pl".into(), module.to_owned(), "-am".into()]);
        }
        words.push("-Dsurefire.failIfNoSpecifiedTests=false".into());
        words.push(format!("-Dtest={}", classes.join(",")));
        words
    }
}

impl Runner for Maven {
    fn order(&self) -> Order {
        Order::Fixed
    }

    fn whole(&self, _workspace: &Workspace, _seed: Option<u32>) -> Call {
        Call {
            words: self.words.clone(),
            ..Call::default()
        }
    }

    fn can_shuffle(&self) -> bool {
        false
    }

    fn only(&self, _workspace: &Workspace, suite: &Suite, tests: &[&Test]) -> Call {
        Call {
            words: self.chosen(suite, tests),
            ..Call::default()
        }
    }

    fn plain(&self, suite: &Suite, tests: &[&Test]) -> Option<Vec<String>> {
        Some(self.chosen(suite, tests))
    }

    fn reporting(&self, _workspace: &Workspace, words: &[String]) -> Call {
        Call {
            words: words.to_vec(),
            ..Call::default()
        }
    }

    fn signs(&self) -> Signs {
        Signs::Output(&["Running ", "Tests run:"])
    }

    /// Only tests of the same module share a run.
    fn reaches(&self, earlier: &Test, later: &Test) -> bool {
        split(&earlier.file).0 == split(&later.file).0
    }

    fn read(&self, workspace: &Workspace) -> io::Result<Log> {
        // This file was emptied right before the run, so the reports of the run are newer.
        let begun = workspace.files.report.metadata()?.modified()?;
        let mut reports = Vec::new();
        find(Path::new(""), DEEPEST, begun, &mut reports)?;
        reports.sort();
        let mut log = Log::default();
        for (_, report, module) in reports {
            let found = junit::read(&report, |_| true)?;
            log.problems.extend(found.problems);
            for entry in found.entries {
                let test = method(&entry.test, &module.to_string_lossy());
                if let Some(outcome) = entry.outcome {
                    log.end(test, "", outcome, entry.message);
                }
            }
        }
        Ok(log)
    }

    fn parse(&self, label: &str) -> Test {
        let (class, name) = label.split_once('#').unwrap_or((label, ""));
        Test {
            file: class.into(),
            name: name.into(),
            label: label.into(),
        }
    }
}

/// The module and the class.
fn split(file: &str) -> (&str, &str) {
    file.split_once(MODULE).unwrap_or(("", file))
}

/// The method of a test case, without the parameters. A name that is no method, as other
/// engines write them, stands for its class, because that is what can be chosen.
fn method(case: &Test, module: &str) -> Test {
    let name = case.name.split(['(', '[', '{']).next().unwrap_or_default();
    let is_method = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "_$".contains(c));
    let class = &case.file;
    let file = if module.is_empty() {
        class.clone()
    } else {
        format!("{module}{MODULE}{class}")
    };
    Test {
        label: if is_method {
            format!("{file}#{name}")
        } else {
            file.clone()
        },
        name: if is_method {
            name.into()
        } else {
            String::new()
        },
        file,
    }
}

/// Finds the reports that are newer than the start of the run, with their time and module.
fn find(
    directory: &Path,
    depth: usize,
    begun: SystemTime,
    reports: &mut Vec<(SystemTime, PathBuf, PathBuf)>,
) -> io::Result<()> {
    let listed = directory.join("target").join(REPORTS);
    if listed.is_dir() {
        for entry in fs::read_dir(listed)? {
            let path = entry?.path();
            let modified = path.metadata()?.modified()?;
            if path.extension().is_some_and(|end| end == "xml") && modified >= begun {
                reports.push((modified, path, directory.to_path_buf()));
            }
        }
    }
    if depth == 0 {
        return Ok(());
    }
    let here = if directory.as_os_str().is_empty() {
        Path::new(".")
    } else {
        directory
    };
    for entry in fs::read_dir(here)? {
        let entry = entry?;
        let is_directory = entry.file_type()?.is_dir();
        if is_directory && entry.path().join("pom.xml").exists() {
            find(
                &directory.join(entry.file_name()),
                depth - 1,
                begun,
                reports,
            )?;
        }
    }
    Ok(())
}
