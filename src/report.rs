//! Writes the findings, for people and for programs.

use std::io::{self, Write};

use serde_json::{Value, json};

use crate::hunt::{Count, Verdict};
use crate::inspect::{Finding, Inspection, Setting};
use crate::shell;
use crate::suite::Outcome;

#[cfg(test)]
mod tests;

const MESSAGE_LINES: usize = 3;
const MESSAGE_WIDTH: usize = 160;
const LIST: usize = 20;

/// What a verdict means, for people.
#[derive(Default)]
struct Told {
    headline: String,
    /// The tests to list under the headline.
    list: Vec<String>,
    rows: Vec<(&'static str, String)>,
    hint: Option<&'static str>,
}

/// Writes one finding for people.
pub fn text(out: &mut impl Write, finding: &Finding, setting: Setting) -> io::Result<()> {
    let mut told = tell(finding, setting);
    if let Some(message) = &finding.message {
        let lines = message.lines().map(str::trim);
        let lines = lines.filter(|line| !is_noise(line));
        for (place, line) in lines.take(MESSAGE_LINES).enumerate() {
            let line: String = printable(&line.replace('\t', " "))
                .chars()
                .take(MESSAGE_WIDTH)
                .collect();
            told.rows
                .push((if place == 0 { "error" } else { "" }, line));
        }
    }
    if let Some(command) = &finding.command {
        let command = shell::join(command.iter().map(String::as_str));
        told.rows.push(("show it", command));
    } else if finding.tried.runs > 0 {
        let hint = "Run by hand with the same tests, the runner does not show it.";
        told.hint.get_or_insert(hint);
    }
    writeln!(out, "{}", told.headline)?;
    if !told.list.is_empty() {
        writeln!(out)?;
    }
    for test in told.list.iter().take(LIST) {
        writeln!(out, "  {}", printable(test))?;
    }
    if told.list.len() > LIST {
        writeln!(out, "  and {} more", told.list.len() - LIST)?;
    }
    writeln!(out)?;
    for (name, value) in told.rows {
        writeln!(out, "  {name:9}  {value}")?;
    }
    for (what, tests) in [
        (
            "The runner knows tests by name only and runs these with the others, needed or not",
            &finding.tied,
        ),
        (
            "No test is named, because these ran without being asked for",
            &finding.strays,
        ),
        (
            "These were left out, because they end the run when others are missing",
            &finding.left_out,
        ),
    ] {
        if !tests.is_empty() {
            let tests: Vec<String> = tests.iter().map(|test| printable(test)).collect();
            writeln!(out, "\n{what}: {}", tests.join(", "))?;
        }
    }
    if let Some(hint) = told.hint {
        writeln!(out, "\n{hint}")?;
    }
    Ok(())
}

fn tell(finding: &Finding, setting: Setting) -> Told {
    let Words { does, done, .. } = Words::of(finding.outcome);
    let test = printable(&finding.test);
    let is_failure = finding.outcome.is_failure();
    let count =
        |count: Count| format!("{done} in {} of {}", count.shown, plural(count.runs, "run"));
    match &finding.verdict {
        Verdict::Caused(cause) => {
            let only = if is_failure { "" } else { "only " };
            let after = match (&finding.files[..], &finding.causes[..]) {
                ([file], _) => format!("any test of {}", printable(file)),
                (_, [cause]) => printable(cause),
                (_, causes) => format!("these {} tests together", causes.len()),
            };
            let is_list = finding.files.is_empty() && finding.causes.len() > 1;
            Told {
                headline: format!("{test} {does} {only}after {after}"),
                list: if is_list {
                    finding.causes.clone()
                } else {
                    Vec::new()
                },
                rows: vec![
                    ("with", count(cause.with)),
                    ("without", count(cause.without)),
                ],
                hint: None,
            }
        }
        Verdict::Always(alone) => Told {
            headline: match (is_failure, setting.has_reset) {
                (true, true) => format!("{test} {does} by itself, not because of another test"),
                (true, false) => format!("{test} {does} alone too"),
                (false, _) => format!("{test} passes in the suite and alone"),
            },
            rows: vec![("alone", count(*alone))],
            hint: (is_failure && !setting.has_reset).then_some(
                "Either it needs no other test for that, or an earlier run left something behind, \
                 such as\na file or a row in a database. To know, give --reset a command that puts \
                 it back.",
            ),
            ..Told::default()
        },
        Verdict::Random { alone, after } => Told {
            headline: format!("{test} {does} at random, also alone"),
            rows: vec![("alone", count(*alone)), ("after all", count(*after))],
            ..Told::default()
        },
        Verdict::Remains { before, after } => Told {
            headline: format!("{test} {does} because of something that stays behind between runs"),
            rows: vec![
                ("at first", format!("alone {}", count(*before))),
                ("later", format!("alone {}", count(*after))),
            ],
            hint: Some("Give --reset a command that puts back files, databases and the like."),
            ..Told::default()
        },
        Verdict::Unseen { alone, after } => Told {
            headline: format!("{test} {done} in the suite and not again"),
            rows: vec![("alone", count(*alone)), ("after all", count(*after))],
            hint: setting.is_parallel.then_some(
                "The suite ran tests at the same time, and here they run one after the other.",
            ),
            ..Told::default()
        },
        Verdict::Unsure {
            smallest,
            alone,
            after,
        } => {
            let mut rows = vec![("alone", count(*alone)), ("after all", count(*after))];
            if let Some(tests) = smallest {
                let tests = plural(tests.len(), "test");
                rows.push(("fewest", format!("{done} after {tests}")));
            }
            Told {
                headline: format!("{test} {done} in the suite, and the cause is not certain"),
                rows,
                hint: finding
                    .strays
                    .is_empty()
                    .then_some("More runs may tell: raise --max-runs."),
                ..Told::default()
            }
        }
    }
}

/// Lines of a message that say where, not what.
fn is_noise(line: &str) -> bool {
    line.is_empty()
        || ["at ", "Error Trace:"]
            .iter()
            .any(|start| line.starts_with(start))
        || line.starts_with("note: run with")
}

struct Words {
    does: &'static str,
    done: &'static str,
    /// For programs.
    name: &'static str,
}

impl Words {
    fn of(outcome: Outcome) -> Self {
        let (does, done, name) = match outcome {
            Outcome::Passed => ("passes", "passed", "passed"),
            Outcome::Failed => ("fails", "failed", "failed"),
            Outcome::Hung => ("hangs", "hung", "hung"),
            Outcome::Crashed => ("crashes the runner", "crashed", "crashed"),
        };
        Self { does, done, name }
    }
}

/// Writes a count with its unit.
pub fn plural(count: impl TryInto<u64>, unit: &str) -> String {
    let count = count.try_into().unwrap_or_default();
    let ending = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{ending}")
}

/// Shows control characters as escapes, so that a name cannot change the terminal.
pub fn printable(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(place) = rest.find(char::is_control) {
        shown.push_str(&rest[..place]);
        rest = &rest[place..];
        if let Some(code) = rest.strip_prefix("\x1b[") {
            // A colour, which is worth nothing here.
            let end = code.find(|c: char| c.is_ascii_alphabetic());
            if let Some(end) = end.filter(|end| code[*end..].starts_with('m')) {
                rest = &code[end + 1..];
                continue;
            }
        }
        let mut characters = rest.chars();
        shown.extend(characters.next().into_iter().flat_map(char::escape_default));
        rest = characters.as_str();
    }
    shown + rest
}

/// Writes everything as one JSON document.
pub fn json(out: &mut impl Write, inspection: &Inspection, runner: &str) -> io::Result<()> {
    let document = json!({
        "runner": runner,
        "tests": inspection.tests,
        "runs": inspection.runs,
        "seed": inspection.seed,
        "reset": inspection.setting.has_reset,
        "findings": inspection.findings.iter().map(finding).collect::<Vec<_>>(),
    });
    writeln!(out, "{document}")
}

fn finding(finding: &Finding) -> Value {
    let count = |count: &Count| json!({"runs": count.runs, "shown": count.shown});
    let (verdict, with, without, alone, after) = match &finding.verdict {
        Verdict::Caused(cause) => ("caused", Some(cause.with), Some(cause.without), None, None),
        Verdict::Always(alone) => ("always", None, None, Some(*alone), None),
        Verdict::Random { alone, after } => ("random", None, None, Some(*alone), Some(*after)),
        Verdict::Remains { before, after } => ("remains", Some(*after), Some(*before), None, None),
        Verdict::Unseen { alone, after } => ("unseen", None, None, Some(*alone), Some(*after)),
        Verdict::Unsure { alone, after, .. } => ("unsure", None, None, Some(*alone), Some(*after)),
    };
    json!({
        "test": finding.test,
        "outcome": Words::of(finding.outcome).name,
        "message": finding.message,
        "verdict": verdict,
        "causes": finding.causes,
        "files": finding.files,
        "tied": finding.tied,
        "strays": finding.strays,
        "left_out": finding.left_out,
        "with": with.as_ref().map(count),
        "without": without.as_ref().map(count),
        "alone": alone.as_ref().map(count),
        "after_all": after.as_ref().map(count),
        "command": finding.command,
        "runs": finding.runs,
    })
}
