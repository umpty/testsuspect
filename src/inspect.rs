//! Runs the suite of the user, finds the tests to explain and explains them.

mod custom;
mod known;

use crate::hunt::{Count, Verdict};
use crate::suite::Outcome;
pub use custom::inspect as inspect_custom;
pub use known::{Choice, inspect};

/// What was found out about one test.
#[derive(Debug, Clone)]
pub struct Finding {
    pub test: String,
    /// How it ended in the suite.
    pub outcome: Outcome,
    pub message: Option<String>,
    pub verdict: Verdict,
    /// The tests of the verdict.
    pub causes: Vec<String>,
    /// The files of which any test is enough.
    pub files: Vec<String>,
    /// Those of the causes that ran because the runner does not tell them apart from
    /// others by name. Whether they are needed is not known.
    pub tied: Vec<String>,
    /// Tests that ran without being asked for. No cause is named then.
    pub strays: Vec<String>,
    /// Tests that could not be examined, because they end the run without the others.
    pub left_out: Vec<String>,
    /// A command that shows it.
    pub command: Option<Vec<String>>,
    /// How often this command was tried, and how often it showed the outcome.
    pub tried: Count,
    pub runs: u32,
}

/// How the runs went that a finding rests on.
#[derive(Debug, Clone, Copy, Default)]
pub struct Setting {
    /// Whether the suite ran tests at the same time.
    pub is_parallel: bool,
    /// Whether everything was put back before each run.
    pub has_reset: bool,
}

/// What came out of all of it.
#[derive(Debug, Clone, Default)]
pub struct Inspection {
    /// How many tests the suite ran.
    pub tests: usize,
    pub runs: u32,
    pub findings: Vec<Finding>,
    pub setting: Setting,
    /// The seed of the shuffled run that failed.
    pub seed: Option<u32>,
}

fn came(outcome: Option<Outcome>) -> &'static str {
    match outcome {
        None => "did not run",
        Some(Outcome::Passed) => "passed",
        Some(Outcome::Failed) => "failed",
        Some(Outcome::Hung) => "hung",
        Some(Outcome::Crashed) => "crashed",
    }
}
