//! The inspection of any other runner, through a command with a place for the tests.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{Finding, Inspection, Setting, came};
use crate::hunt::{Count, Field, Hunt, Runs, Seen, Verdict, number};
use crate::lab::{Lab, Stop, unfinished};
use crate::process::{End, describe};
use crate::runner::{Call, Custom, junit};
use crate::suite::{Log, Outcome};

/// Runs of the subject alone, before anything else can leave something behind.
const ALONE: u32 = 2;
/// Runs of the cause without the subject, to see that it does not fail by itself.
const CONTROLS: u32 = 3;
/// Exit codes from here on are signals, as shells report them.
const SIGNALS: i32 = 128;

/// Explains one test of the list.
pub fn inspect(
    lab: &mut Lab<'_>,
    custom: &Custom,
    subject: &str,
    most_runs: u32,
) -> Result<Inspection, Stop> {
    let before: Vec<&str> = custom
        .tests
        .iter()
        .map(String::as_str)
        .filter(|test| *test != subject)
        .collect();
    let mut bench = Bench {
        lab,
        custom,
        before: &before,
        subject,
        target: Outcome::Failed,
        names: HashSet::new(),
        message: None,
    };
    let mut alone = Vec::new();
    for _ in 0..ALONE {
        alone.push(bench.outcome(&[], true)?);
    }
    let everything: Vec<usize> = (0..before.len()).collect();
    let after = bench.outcome(&everything, true)?;
    bench.target = after;
    let reads_results = custom.junit.is_some() || custom.template.has_report();
    if after.is_failure() && !reads_results {
        let others = bench.outcome(&everything, false)?;
        if others.is_failure() {
            return Err(Stop::plain(format!(
                "the other tests fail without {subject} too, so the exit code cannot tell what \
                 {subject} does. Let the runner write its results as JUnit XML to {{junit}}"
            )));
        }
    }
    let start = custom.tests.iter().position(|test| test == subject);
    let all = number(before.len().max(1));
    let weights = (0..before.len()).map(|test| match start {
        // The list may have another order than the suite, but probably has not.
        Some(start) if start > 0 && test < start => 1.0 + all / number(start),
        _ => 1.0,
    });
    let field = Field {
        weights: weights.collect(),
        groups: everything.iter().map(|test| *test..test + 1).collect(),
    };
    let is_shown = |outcome: &&Outcome| **outcome == after;
    let shown = alone.iter().filter(is_shown).count();
    let most = most_runs.saturating_sub(bench.lab.runs() + CONTROLS);
    let mut hunt = Hunt::new(&mut bench, field, most);
    hunt.saw_alone(Count {
        shown: u32::try_from(shown).unwrap_or(ALONE),
        runs: ALONE,
    });
    let verdict = hunt.verdict()?;
    let mut finding = Finding {
        test: subject.to_owned(),
        outcome: after,
        message: bench.message.clone(),
        verdict: verdict.clone(),
        causes: Vec::new(),
        files: Vec::new(),
        tied: Vec::new(),
        strays: Vec::new(),
        left_out: Vec::new(),
        command: None,
        tried: Count::default(),
        runs: 0,
    };
    let shown = match &verdict {
        Verdict::Caused(cause) => cause.tests.clone(),
        Verdict::Unsure {
            smallest: Some(tests),
            ..
        } => tests.clone(),
        _ => Vec::new(),
    };
    if matches!(verdict, Verdict::Caused(_)) && after.is_failure() && !reads_results {
        bench.check_that_only_the_subject_fails(&shown)?;
    }
    if matches!(verdict, Verdict::Caused(_)) {
        finding.causes = shown.iter().map(|test| before[*test].to_owned()).collect();
    }
    if custom.template.stands_alone() {
        let mut tests: Vec<&str> = shown.iter().map(|test| before[*test]).collect();
        tests.push(subject);
        finding.command = Some(custom.template.fill(&tests, "", ""));
    }
    finding.runs = bench.lab.runs();
    Ok(Inspection {
        tests: custom.tests.len(),
        runs: finding.runs,
        findings: vec![finding],
        setting: Setting {
            is_parallel: false,
            has_reset: bench.lab.has_reset(),
        },
        ..Inspection::default()
    })
}

struct Bench<'a, 'b> {
    lab: &'a mut Lab<'b>,
    custom: &'a Custom,
    before: &'a [&'a str],
    subject: &'a str,
    target: Outcome,
    /// The names that the results of the subject have.
    names: HashSet<(String, String)>,
    message: Option<String>,
}

impl Runs for Bench<'_, '_> {
    type Stop = Stop;

    fn run(&mut self, before: &[usize]) -> Result<Seen, Stop> {
        let outcome = self.outcome(before, true)?;
        Ok(if outcome == self.target {
            Seen::Shown
        } else {
            Seen::Missed
        })
    }
}

impl Bench<'_, '_> {
    /// Runs the causes without the subject. The exit code is about all of them.
    fn check_that_only_the_subject_fails(&mut self, causes: &[usize]) -> Result<(), Stop> {
        let subject = self.subject;
        for _ in 0..CONTROLS {
            if self.outcome(causes, false)?.is_failure() {
                let causes: Vec<&str> = causes.iter().map(|test| self.before[*test]).collect();
                return Err(Stop::plain(format!(
                    "{} fail without {subject} too, so the exit code cannot tell what {subject} \
                     does. Let the runner write its results as JUnit XML to {{junit}}",
                    causes.join(" and "),
                )));
            }
        }
        Ok(())
    }

    /// Runs chosen tests, with the subject last or without it.
    fn outcome(&mut self, before: &[usize], with_subject: bool) -> Result<Outcome, Stop> {
        let mut tests: Vec<&str> = before.iter().map(|test| self.before[*test]).collect();
        let what = match (with_subject, before.len()) {
            (true, 0) => format!("{} alone", self.subject),
            (true, 1) => format!("{} after 1 test", self.subject),
            (true, count) => format!("{} after {count} tests", self.subject),
            (false, 1) => format!("1 test without {}", self.subject),
            (false, count) => format!("{count} tests without {}", self.subject),
        };
        if with_subject {
            tests.push(self.subject);
        }
        let list = self.lab.workspace.directory.join("list");
        let report = self.lab.workspace.files.report.clone();
        let words =
            self.custom
                .template
                .fill(&tests, &list.to_string_lossy(), &report.to_string_lossy());
        let call = Call {
            words,
            environment: Vec::new(),
            inputs: vec![(list, tests.join("\n") + "\n")],
        };
        let old = self.custom.junit.as_deref().map_or_default(stamps);
        let ran = self.lab.run(&call, &what)?;
        let outcome = match ran.end {
            End::Stalled => Outcome::Hung,
            End::Exited(status) => match status.code() {
                Some(0) => Outcome::Passed,
                Some(127) => {
                    let message = format!("the command cannot run: {}", describe(status));
                    return Err(self.lab.failure(message));
                }
                Some(code) if code < SIGNALS => Outcome::Failed,
                _ => Outcome::Crashed,
            },
        };
        let log = match (&self.custom.junit, self.custom.template.has_report()) {
            (Some(path), _) => junit::read(path, |path| old.get(path) != Some(&stamp(path))),
            (None, true) => junit::read(&report, |path| {
                path.metadata().is_ok_and(|metadata| metadata.len() > 0)
            }),
            (None, false) => {
                self.lab.report(&what, came(Some(outcome)), &ran);
                return Ok(outcome);
            }
        }
        .map_err(|error| Stop::File {
            path: self.custom.junit.clone().unwrap_or(report),
            error,
        })?;
        let outcome = if with_subject {
            self.result(&log, unfinished(&ran).unwrap_or(Outcome::Passed))?
        } else {
            outcome
        };
        self.lab.report(&what, came(Some(outcome)), &ran);
        Ok(outcome)
    }

    /// Finds the results of the subject. Its names are those of the first run, which
    /// had nothing else.
    fn result(&mut self, log: &Log, unfinished: Outcome) -> Result<Outcome, Stop> {
        if self.names.is_empty() {
            self.names = log
                .entries
                .iter()
                .map(|entry| (entry.test.file.clone(), entry.test.name.clone()))
                .collect();
            if self.names.is_empty() {
                let problem = log.problems.first().map_or("", String::as_str);
                let message = format!("no results of {} {problem}", self.subject);
                return Err(self.lab.failure(message.trim_end()));
            }
        }
        let mut entries = log
            .entries
            .iter()
            .filter(|entry| {
                self.names
                    .contains(&(entry.test.file.clone(), entry.test.name.clone()))
            })
            .peekable();
        if entries.peek().is_none() {
            return Ok(unfinished);
        }
        let failed = entries.find(|entry| entry.outcome == Some(Outcome::Failed));
        if let Some(entry) = failed {
            self.message.clone_from(&entry.message);
            return Ok(Outcome::Failed);
        }
        Ok(Outcome::Passed)
    }
}

/// When the reports were written, to tell new ones from old ones.
fn stamps(path: &Path) -> BTreeMap<PathBuf, Option<(SystemTime, u64)>> {
    let mut paths = vec![path.to_path_buf()];
    if let Ok(entries) = path.read_dir() {
        paths.extend(entries.filter_map(Result::ok).map(|entry| entry.path()));
    }
    paths
        .into_iter()
        .map(|path| (path.clone(), stamp(&path)))
        .collect()
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let metadata = path.metadata().ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}
