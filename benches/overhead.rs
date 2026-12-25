//! Measures the start of the program and what it adds to each run of a command, and
//! fails when a budget of `docs/brief.md` is exceeded.
#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

const BINARY: &str = env!("CARGO_BIN_EXE_testsuspect");
const STARTS: usize = 200;
const ROUNDS: usize = 20;
const MOST_START: Duration = Duration::from_millis(50);
const MOST_PER_RUN: Duration = Duration::from_millis(25);

fn main() -> ExitCode {
    match measure() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            ExitCode::FAILURE
        }
    }
}

/// Returns whether every budget is met.
fn measure() -> io::Result<bool> {
    let mut out = io::stdout().lock();
    let mut starts = Vec::new();
    for _ in 0..STARTS {
        starts.push(time(Command::new(BINARY).arg("--version"))?);
    }
    starts.sort();
    let start = starts[STARTS * 99 / 100];
    writeln!(
        out,
        "start: median {:?}, 99th percentile {start:?}, maximum {:?}",
        starts[STARTS / 2],
        starts[STARTS - 1]
    )?;

    let directory = tempfile::tempdir()?;
    let list = directory.path().join("list");
    let names: String = (0..1000).map(|number| number.to_string() + "\n").collect();
    std::fs::write(&list, names)?;
    let script =
        "for test; do [ $test = 700 ] && dirty=1; done; [ \"$test\" != 999 ] || [ -z \"$dirty\" ]";
    let mut alone = Vec::new();
    let mut added = Vec::new();
    for _ in 0..ROUNDS {
        alone.push(time(Command::new("sh").args(["-c", script, "x"]))?);
        let mut find = Command::new(BINARY);
        find.args(["find", "--json", "--test", "999", "--tests"]);
        find.arg(&list).args(["sh", "-c", script, "x", "{}"]);
        let begun = Instant::now();
        let output = find.stderr(Stdio::null()).output()?;
        let elapsed = begun.elapsed();
        let document: Value = serde_json::from_slice(&output.stdout)?;
        let runs = document["runs"].as_u64().unwrap_or_default();
        let all = u32::try_from(runs).unwrap_or(u32::MAX);
        if output.status.code() != Some(1) || all == 0 {
            return Err(io::Error::other(format!("not found: {document}")));
        }
        added.push(elapsed / all);
    }
    alone.sort();
    added.sort();
    let own = added[ROUNDS / 2].saturating_sub(alone[ROUNDS / 2]);
    writeln!(
        out,
        "one run of a shell script: {:?}, under testsuspect {:?}, added {own:?}",
        alone[ROUNDS / 2],
        added[ROUNDS / 2]
    )?;
    Ok(start < MOST_START && own < MOST_PER_RUN)
}

fn time(command: &mut Command) -> io::Result<Duration> {
    let begun = Instant::now();
    command.stdout(Stdio::null()).status()?;
    Ok(begun.elapsed())
}
