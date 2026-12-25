//! Runs a command of the user and leaves nothing of it behind.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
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
    /// The longest time without any output.
    pub quiet: Duration,
    /// The longest time without a test that started or ended, once the first did.
    pub gap: Duration,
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

/// What tells that a test started or ended while a command runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signs {
    /// Growth of the report.
    Report,
    /// Any of these texts in the standard output.
    Output(&'static [&'static str]),
    /// Nothing does.
    Unknown,
}

/// How long to wait for a command. It counts as hung when any of these is over.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// Without any output.
    pub silence: Duration,
    /// Without a test that starts or ends, once the first did.
    pub gap: Duration,
    /// Altogether.
    pub whole: Duration,
}

impl Patience {
    const ENDLESS: Self = Self {
        silence: Duration::MAX,
        gap: Duration::MAX,
        whole: Duration::MAX,
    };
}

/// What a command did since the last look.
#[derive(Debug, Clone, Copy, Default)]
struct Progress {
    has_output: bool,
    has_sign: bool,
}

/// Follows what a command writes.
struct Meter<'a> {
    files: &'a Files,
    signs: Signs,
    size: u64,
    report: u64,
    /// The place in the output up to which signs were looked for.
    read: u64,
}

impl Meter<'_> {
    fn look(&mut self) -> Result<Progress, Failure> {
        let size = self.files.size();
        if size > MOST_OUTPUT {
            return Err(Failure::TooMuch);
        }
        let has_output = size != self.size;
        self.size = size;
        Ok(Progress {
            has_output,
            has_sign: has_output && self.has_sign(),
        })
    }

    fn has_sign(&mut self) -> bool {
        match self.signs {
            Signs::Unknown => false,
            Signs::Report => {
                let before = self.report;
                let metadata = self.files.report.metadata();
                self.report = metadata.map_or(before, |metadata| metadata.len());
                self.report != before
            }
            // Without the output there are no signs, and the silence still counts.
            Signs::Output(texts) => self.finds(texts).unwrap_or(false),
        }
    }

    fn finds(&mut self, texts: &[&str]) -> io::Result<bool> {
        let mut file = File::open(&self.files.stdout)?;
        file.seek(SeekFrom::Start(self.read))?;
        let mut new = Vec::new();
        file.read_to_end(&mut new)?;
        // Only whole lines, so that no sign is cut in two.
        let end = new.iter().rposition(|byte| *byte == b'\n');
        let whole = &new[..end.map_or(0, |end| end + 1)];
        self.read += u64::try_from(whole.len()).unwrap_or_default();
        let whole = String::from_utf8_lossy(whole);
        Ok(texts.iter().any(|text| whole.contains(text)))
    }
}

/// Runs the command in a process group of its own, so that it can be ended with all
/// that it started, and waits until all of that is gone.
pub fn run(
    command: &mut Command,
    files: &Files,
    signs: Signs,
    patience: &Patience,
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
    let mut meter = Meter {
        files,
        signs,
        size: 0,
        report: 0,
        read: 0,
    };
    supervise(command, patience, interrupt, || meter.look())
}

/// Runs the command with the terminal of this program as output.
pub fn show(command: &mut Command, interrupt: &Interrupt) -> Result<Ran, Failure> {
    command.stdin(Stdio::null());
    supervise(command, &Patience::ENDLESS, interrupt, || {
        Ok(Progress::default())
    })
}

fn supervise(
    command: &mut Command,
    patience: &Patience,
    interrupt: &Interrupt,
    mut look: impl FnMut() -> Result<Progress, Failure>,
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
    let (mut sign, mut gap) = (None::<Instant>, Duration::ZERO);
    loop {
        if let Some(status) = group.child.try_wait().map_err(Failure::Wait)? {
            let elapsed = begun.elapsed();
            let left_behind = !group.is_gone_within(LINGER);
            group.end(&SWEEP, interrupt);
            return Ok(Ran {
                end: End::Exited(status),
                elapsed,
                quiet: quiet.max(last.elapsed()),
                gap: gap.max(sign.map_or(Duration::ZERO, |sign| sign.elapsed())),
                left_behind,
            });
        }
        if let Some(signal) = interrupt.signal() {
            group.end(&STOP, interrupt);
            return Err(Failure::Interrupted(signal));
        }
        let progress = look()?;
        quiet = quiet.max(last.elapsed());
        let since = sign.map_or(Duration::ZERO, |sign| sign.elapsed());
        gap = gap.max(since);
        if progress.has_output {
            last = Instant::now();
        }
        if progress.has_sign {
            sign = Some(Instant::now());
        }
        let is_quiet = last.elapsed() > patience.silence;
        let is_stuck = !progress.has_sign && since > patience.gap;
        if is_quiet || is_stuck || begun.elapsed() > patience.whole {
            group.end(&STOP, interrupt);
            return Ok(Ran {
                end: End::Stalled,
                elapsed: begun.elapsed(),
                quiet,
                gap,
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
            .is_some_and(|id| test_kill_process_group(id).is_ok() && has_living(id))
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

/// Whether any process of the group still runs. In a container without an init process
/// nobody collects the orphans that ended, and the system counts them as part of it.
#[cfg(target_os = "linux")]
fn has_living(group: Pid) -> bool {
    let group = group.as_raw_nonzero().to_string();
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return true;
    };
    processes.filter_map(Result::ok).any(|process| {
        let stat = std::fs::read_to_string(process.path().join("stat")).unwrap_or_default();
        // The state, the parent and the group follow the name, which can hold anything.
        let mut fields = stat
            .rsplit_once(')')
            .map_or("", |(_, rest)| rest)
            .split(' ');
        let state = fields.nth(1);
        fields.nth(1) == Some(&group) && !matches!(state, Some("Z" | "X"))
    })
}

#[cfg(not(target_os = "linux"))]
fn has_living(_group: Pid) -> bool {
    true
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
