//! Runs commands one after the other and keeps what all runs share: the files, the
//! patience and the number of runs.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use tempfile::TempDir;

use crate::process::{self, End, Failure, Interrupt, Ran};
use crate::report::printable;
use crate::runner::{Call, Workspace};
use crate::suite::Outcome;

/// How much longer than the longest silence so far a run may be silent.
const PATIENCE: u32 = 5;
const LEAST_PATIENCE: Duration = Duration::from_secs(10);
const TAIL: usize = 20;

/// What a run is about to do, and how it went.
#[derive(Debug, Clone)]
pub enum Notice<'a> {
    Begin {
        run: u32,
        what: &'a str,
    },
    End {
        run: u32,
        what: &'a str,
        came: &'a str,
        elapsed: Duration,
    },
    /// Something to know, once.
    Note(&'a str),
}

#[derive(Debug, thiserror::Error)]
pub enum Stop {
    #[error(transparent)]
    Process(#[from] Failure),
    #[error("cannot use {path}: {error}")]
    File { path: PathBuf, error: io::Error },
    #[error("the command given with --reset failed with {0}")]
    Reset(String),
    #[error("{}{}", clean(.message), tail(.output))]
    Runner { message: String, output: String },
}

impl Stop {
    pub(crate) fn plain(message: impl Into<String>) -> Self {
        Self::Runner {
            message: message.into(),
            output: String::new(),
        }
    }
}

/// Several lines without anything that could change the terminal.
fn clean(message: &str) -> String {
    let lines: Vec<String> = message.lines().map(printable).collect();
    lines.join("\n")
}

fn tail(output: &str) -> String {
    if output.trim().is_empty() {
        return String::new();
    }
    let lines: Vec<&str> = output.trim_end().lines().collect();
    let last = lines[lines.len().saturating_sub(TAIL)..].iter();
    let last: Vec<String> = last.map(|line| printable(line)).collect();
    let last = last.join("\n  ");
    format!(". The end of its output:\n\n  {last}")
}

pub struct Lab<'a> {
    pub workspace: Workspace,
    pub interrupt: &'a Interrupt,
    pub notify: &'a mut dyn FnMut(Notice<'_>),
    /// The longest silence before a run counts as hung.
    limit: Duration,
    longest: Option<Duration>,
    reset: Option<String>,
    runs: u32,
    told_leftovers: bool,
    _directory: TempDir,
}

impl<'a> Lab<'a> {
    pub fn new(
        joins_output: bool,
        limit: Duration,
        reset: Option<String>,
        interrupt: &'a Interrupt,
        notify: &'a mut dyn FnMut(Notice<'_>),
    ) -> Result<Self, Stop> {
        let directory = tempfile::Builder::new()
            .prefix("testsuspect-")
            .tempdir()
            .map_err(|error| Stop::File {
                path: std::env::temp_dir(),
                error,
            })?;
        // Runners compare paths, and the temporary directory is often a link.
        let path = directory
            .path()
            .canonicalize()
            .unwrap_or_else(|_| directory.path().to_path_buf());
        Ok(Self {
            workspace: Workspace::new(&path, joins_output),
            interrupt,
            notify,
            limit,
            longest: None,
            reset,
            runs: 0,
            told_leftovers: false,
            _directory: directory,
        })
    }

    pub fn runs(&self) -> u32 {
        self.runs
    }

    /// Forgets how long runs took so far, and waits as long as the user allows.
    pub fn wait_longer(&mut self) {
        self.longest = None;
    }

    fn patience(&self) -> Duration {
        self.longest.map_or(self.limit, |longest| {
            (longest * PATIENCE).max(LEAST_PATIENCE).min(self.limit)
        })
    }

    /// Runs a command and tells how it went. `what` names it for the user.
    pub fn run(&mut self, call: &Call, what: &str) -> Result<Ran, Stop> {
        self.reset()?;
        for (path, content) in &call.inputs {
            fs::write(path, content).map_err(|error| Stop::File {
                path: path.clone(),
                error,
            })?;
        }
        self.runs += 1;
        let run = self.runs;
        (self.notify)(Notice::Begin { run, what });
        let mut command = Command::new(&call.words[0]);
        command.args(&call.words[1..]);
        command.envs(call.environment.iter().map(|(name, value)| (name, value)));
        let ran = process::run(
            &mut command,
            &self.workspace.files,
            self.patience(),
            self.interrupt,
        )?;
        if ran.end != End::Stalled {
            self.longest = self.longest.max(Some(ran.quiet));
        }
        if ran.left_behind && !self.told_leftovers {
            self.told_leftovers = true;
            (self.notify)(Notice::Note(
                "the command left processes behind, which are ended after each run",
            ));
        }
        Ok(ran)
    }

    /// Tells how the last run went.
    pub fn report(&mut self, what: &str, came: &str, ran: &Ran) {
        (self.notify)(Notice::End {
            run: self.runs,
            what,
            came,
            elapsed: ran.elapsed,
        });
    }

    fn reset(&mut self) -> Result<(), Stop> {
        let Some(script) = &self.reset else {
            return Ok(());
        };
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        let ran = process::run(
            &mut command,
            &self.workspace.files,
            self.limit,
            self.interrupt,
        )?;
        match ran.end {
            End::Exited(status) if status.success() => Ok(()),
            End::Exited(status) => Err(Stop::Reset(process::describe(status))),
            End::Stalled => Err(Stop::Reset("no end in sight".into())),
        }
    }

    /// What the last run wrote, both streams.
    pub fn output(&self) -> String {
        let files = &self.workspace.files;
        let mut paths = vec![&files.stdout];
        if files.stderr != files.stdout {
            paths.push(&files.stderr);
        }
        paths
            .into_iter()
            .filter_map(|path| fs::read(path).ok())
            .map(|text| String::from_utf8_lossy(&text).into_owned())
            .collect()
    }

    /// A failure of the runner itself, with the end of what it wrote.
    pub fn failure(&self, message: impl Into<String>) -> Stop {
        Stop::Runner {
            message: message.into(),
            output: self.output(),
        }
    }
}

/// What a test that never ended counts as. Nothing after a run that succeeded.
pub fn unfinished(ran: &Ran) -> Option<Outcome> {
    match ran.end {
        End::Stalled => Some(Outcome::Hung),
        End::Exited(status) if status.success() => None,
        End::Exited(_) => Some(Outcome::Crashed),
    }
}
