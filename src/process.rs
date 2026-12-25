//! Runs a command of the user and leaves nothing of it behind.

use std::fs::File;
use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use rustix::process::{
    Pid, Signal, WaitOptions, kill_process_group, test_kill_process_group, waitpgid,
};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

const SHORTEST_LOOK: Duration = Duration::from_millis(1);
const LONGEST_LOOK: Duration = Duration::from_millis(20);
/// How long a command has to clean up after each signal.
const STOP: [(Signal, Duration); 3] = [
    (Signal::INT, Duration::from_secs(3)),
    (Signal::TERM, Duration::from_secs(1)),
    (Signal::KILL, Duration::from_secs(2)),
];
/// The same for what is left when the command itself has ended.
const SWEEP: [(Signal, Duration); 2] = [
    (Signal::TERM, Duration::from_secs(1)),
    (Signal::KILL, Duration::from_secs(2)),
];
/// How long the processes of a command may outlive it without being left behind.
const LINGER: Duration = Duration::from_millis(100);
/// What a command may write before it is stopped, for the output and the report each.
const MOST_OUTPUT: u64 = 2 << 30;

/// Remembers a signal that asks this program to stop.
#[derive(Debug, Clone, Default)]
pub struct Interrupt(Arc<AtomicUsize>);

impl Interrupt {
    /// Catches the signals from now on.
    pub fn listen() -> io::Result<Self> {
        let interrupt = Self::default();
        for (signal, number) in [(SIGINT, 2), (SIGTERM, 15), (SIGHUP, 1)] {
            signal_hook::flag::register_usize(signal, Arc::clone(&interrupt.0), number)?;
        }
        Ok(interrupt)
    }

    /// The number of the signal, or nothing.
    pub fn signal(&self) -> Option<u8> {
        u8::try_from(self.0.load(Ordering::Relaxed))
            .ok()
            .filter(|signal| *signal != 0)
    }

    fn take(&self) -> Option<u8> {
        u8::try_from(self.0.swap(0, Ordering::Relaxed))
            .ok()
            .filter(|signal| *signal != 0)
    }

    fn put(&self, signal: u8) {
        self.0.store(signal.into(), Ordering::Relaxed);
    }
}

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Exited(ExitStatus),
    /// Stopped, because it made no progress for too long.
    Stalled,
}

/// A command that ended.
#[derive(Debug, Clone, Copy)]
pub struct Ran {
    pub end: End,
    pub elapsed: Duration,
    /// The longest time without any progress.
    pub quiet: Duration,
    /// Processes that were still there afterwards, and were ended.
    pub left_behind: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum Failure {
    #[error("cannot start {program}: {error}")]
    Start { program: String, error: io::Error },
    #[error("cannot write to {path}: {error}")]
    Output { path: PathBuf, error: io::Error },
    #[error("cannot wait for the command: {0}")]
    Wait(io::Error),
    #[error("the command wrote more than 2 GiB of output")]
    TooMuch,
    #[error("stopped by signal {0}")]
    Interrupted(u8),
}

/// Where the output of a command goes. Growth of any of the files is progress.
#[derive(Debug, Clone)]
pub struct Files {
    pub stdout: PathBuf,
    pub stderr: PathBuf,
    pub report: PathBuf,
}

impl Files {
    fn size(&self) -> u64 {
        [&self.stdout, &self.stderr, &self.report]
            .iter()
            .filter_map(|path| path.metadata().ok())
            .map(|metadata| metadata.len())
            .sum()
    }
}

/// Runs the command in a process group of its own, so that it can be ended with all
/// that it started, and waits until all of that is gone.
pub fn run(
    command: &mut Command,
    files: &Files,
    stall: Duration,
    interrupt: &Interrupt,
) -> Result<Ran, Failure> {
    let create = |path: &Path| {
        File::create(path).map_err(|error| Failure::Output {
            path: path.to_path_buf(),
            error,
        })
    };
    create(&files.report)?;
    let stdout = create(&files.stdout)?;
    let stderr = if files.stdout == files.stderr {
        stdout.try_clone().map_err(Failure::Wait)?
    } else {
        create(&files.stderr)?
    };
    command.stdin(Stdio::null()).stdout(stdout).stderr(stderr);
    let mut size = 0;
    supervise(command, stall, interrupt, || {
        let before = size;
        size = files.size();
        if size > MOST_OUTPUT {
            return Err(Failure::TooMuch);
        }
        Ok(size != before)
    })
}

/// Runs the command with the terminal of this program as output.
pub fn show(command: &mut Command, interrupt: &Interrupt) -> Result<Ran, Failure> {
    command.stdin(Stdio::null());
    supervise(command, Duration::MAX, interrupt, || Ok(false))
}

fn supervise(
    command: &mut Command,
    stall: Duration,
    interrupt: &Interrupt,
    mut has_progress: impl FnMut() -> Result<bool, Failure>,
) -> Result<Ran, Failure> {
    let begun = Instant::now();
    let child = command
        .process_group(0)
        .spawn()
        .map_err(|error| Failure::Start {
            program: command.get_program().to_string_lossy().into_owned(),
            error,
        })?;
    let mut group = Group::new(child);
    let (mut last, mut quiet) = (begun, Duration::ZERO);
    loop {
        if let Some(status) = group.child.try_wait().map_err(Failure::Wait)? {
            let elapsed = begun.elapsed();
            let left_behind = !group.is_gone_within(LINGER);
            group.end(&SWEEP, interrupt);
            return Ok(Ran {
                end: End::Exited(status),
                elapsed,
                quiet: quiet.max(last.elapsed()),
                left_behind,
            });
        }
        if let Some(signal) = interrupt.signal() {
            group.end(&STOP, interrupt);
            return Err(Failure::Interrupted(signal));
        }
        if has_progress()? {
            last = Instant::now();
        }
        quiet = quiet.max(last.elapsed());
        if last.elapsed() > stall {
            group.end(&STOP, interrupt);
            return Ok(Ran {
                end: End::Stalled,
                elapsed: begun.elapsed(),
                quiet,
                left_behind: false,
            });
        }
        // The end is noticed late by a twentieth of the time that the command took.
        sleep((begun.elapsed() / 20).clamp(SHORTEST_LOOK, LONGEST_LOOK));
    }
}

/// A command with everything it started. Nothing of it survives this value.
struct Group {
    child: Child,
    id: Option<Pid>,
    is_over: bool,
}

impl Group {
    fn new(child: Child) -> Self {
        let id = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
        Self {
            child,
            id,
            is_over: false,
        }
    }

    fn is_alive(&self) -> bool {
        self.id
            .is_some_and(|id| test_kill_process_group(id).is_ok())
    }

    /// Takes the status of what has ended, without which the group counts as alive.
    /// As the first process of a container this program also gets the orphans.
    fn reap(&mut self) {
        if let (Ok(Some(_)), Some(id)) = (self.child.try_wait(), self.id) {
            while let Ok(Some(_)) = waitpgid(id, WaitOptions::NOHANG) {}
        }
    }

    /// Gives what is about to end by itself the time to do so.
    fn is_gone_within(&mut self, time: Duration) -> bool {
        let begun = Instant::now();
        loop {
            self.reap();
            if !self.is_alive() {
                return true;
            }
            if begun.elapsed() > time {
                return false;
            }
            sleep(SHORTEST_LOOK);
        }
    }

    /// Asks the group to end, then insists. Another signal to this program while it
    /// waits ends the group at once.
    fn end(&mut self, steps: &[(Signal, Duration)], interrupt: &Interrupt) {
        self.is_over = true;
        let asked = interrupt.take();
        let mut again = None;
        for &(signal, grace) in steps {
            if again.is_some() && signal != Signal::KILL {
                continue;
            }
            let Some(id) = self.id.filter(|_| self.is_alive()) else {
                break;
            };
            // It may be gone since the last look, which is what is wanted.
            let _ = kill_process_group(id, signal);
            let begun = Instant::now();
            while begun.elapsed() < grace && (again.is_none() || signal == Signal::KILL) {
                self.reap();
                if !self.is_alive() {
                    break;
                }
                again = again.or(interrupt.take());
                sleep(LONGEST_LOOK);
            }
        }
        if let Some(signal) = asked.or(again) {
            interrupt.put(signal);
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        if !self.is_over {
            self.end(&STOP, &Interrupt::default());
        }
    }
}

/// The signal that ended a command, or its exit code, in words.
pub fn describe(status: ExitStatus) -> String {
    match (status.signal(), status.code()) {
        (Some(signal), _) => format!("ended by signal {signal}"),
        (_, Some(code)) => format!("exit code {code}"),
        _ => "ended".into(),
    }
}
