//! Reads the report that the plugins in `assets` write: one JSON object per line.

use std::fs;
use std::io;
use std::path::Path;

use serde::Deserialize;

use crate::suite::{Log, Outcome, Test};

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
enum Event {
    Info {
        seed: Option<String>,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        parallel: bool,
        version: Option<String>,
        root: Option<String>,
    },
    Paths {
        paths: Vec<String>,
    },
    Problem {
        message: String,
    },
    Start(Named),
    Result {
        #[serde(flatten)]
        test: Named,
        result: String,
        message: Option<String>,
    },
}

#[derive(Deserialize)]
struct Named {
    file: String,
    name: String,
    title: Option<String>,
    #[serde(default)]
    worker: String,
}

/// Reads the report. `label` makes the label of a test from its file, name and title.
/// A line that was cut off by a crash is left out.
pub(super) fn read(
    path: &Path,
    label: impl Fn(&str, &str, Option<&str>) -> String,
) -> io::Result<Log> {
    let report = fs::read(path)?;
    let report = String::from_utf8_lossy(&report);
    let mut log = Log::default();
    let named = |test: Named| {
        let label = label(&test.file, &test.name, test.title.as_deref());
        let Named {
            file, name, worker, ..
        } = test;
        (Test { file, name, label }, worker)
    };
    for event in report
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
    {
        match event {
            Event::Info {
                seed,
                paths,
                parallel,
                version,
                root,
            } => {
                log.seed = seed;
                log.paths = paths;
                log.is_parallel = parallel;
                log.version = version;
                log.root = root;
            }
            Event::Paths { paths } => log.paths = paths,
            Event::Problem { message } => log.problems.push(message),
            Event::Start(test) => {
                let (test, worker) = named(test);
                log.start(test, &worker);
            }
            Event::Result {
                test,
                result,
                message,
            } => {
                let (test, worker) = named(test);
                match result.as_str() {
                    "passed" => log.end(test, &worker, Outcome::Passed, None),
                    "failed" => log.end(test, &worker, Outcome::Failed, message),
                    _ => log.skip(test),
                }
            }
        }
    }
    Ok(log)
}

/// Writes the tests to choose, for the plugins.
pub(super) fn list(tests: &[&Test]) -> String {
    let tests: Vec<_> = tests
        .iter()
        .map(|test| serde_json::json!({"file": test.file, "name": test.name}))
        .collect();
    serde_json::Value::from(tests).to_string()
}
