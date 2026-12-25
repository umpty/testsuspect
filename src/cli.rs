//! The command line: arguments in, output and exit code out.

use std::fmt::Display;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command as Process, ExitCode};
use std::time::Duration;

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};

use crate::hunt::Verdict;
use crate::inspect::{Choice, Inspection, inspect, inspect_custom};
use crate::lab::{Lab, Notice, Stop};
use crate::process::{self, End, Failure, Interrupt, Signs};
use crate::report::{self, plural, printable};
use crate::runner::{Call, Custom, Kind, Order, Template, Workspace};
use crate::status::Status;
use crate::suite::{Outcome, Suite, Test};

const NOTHING: u8 = 0;
const FOUND: u8 = 1;
const WRONG_USAGE: u8 = 2;
const UNFINISHED: u8 = 3;
const KILLED_BY_SIGNAL: u8 = 128;

const HELP: &str = "\
Examples:
  testsuspect find pytest
  testsuspect find --test login npx jest

Exit codes:
  0    no test fails, or the named test passes alone too
  1    a failing test was explained
  2    wrong usage
  3    a run or the search could not finish, the runner failed and none of its
       tests did, or the cause is not certain
  130  stopped by Ctrl-C
  143  stopped by a termination signal";

const FIND_HELP: &str = "\
The command is the one that you run the suite with. It is run as it is, to
see which tests fail, and then again and again with fewer tests, one after
the other. testsuspect knows pytest, Jest, Vitest, PHPUnit, Pest, RSpec,
go test, cargo test, cargo nextest and Maven. A test is only blamed when runs
with it and without it differ by more than chance explains.

Any other runner works with --tests, --test and a place for the tests in the
command:
  {}       every test as an argument of its own, also in --only={}
  '{,}'    all tests in one argument, with a comma or another sign between
  {file}   the path of a file with one test per line
  {junit}  the path to write the results to, as JUnit XML. Without it and
           without --junit, the exit code tells whether the test failed

With --json the document has:
  runner, tests, runs  the runner, and how many tests and runs there were
  seed                 the --shuffle order that failed, or null
  reset                whether --reset was given
  findings             one object for each test that was explained:
    test, outcome      its name, and how it ended in the suite: passed, failed,
                       hung or crashed. The counts below are about this outcome
    message            the message of the failure, or null
    verdict            caused, always, random, remains, unseen or unsure. Without
                       --reset, always can also mean that something stays behind
    causes             the tests that together cause it, in order. Empty for
                       every verdict but caused
    files              files of which any test causes it
    tied               causes that may not be needed: the runner knows tests by
                       name only and cannot leave them out
    strays             tests that ran without being asked for
    left_out           tests that end the run when others are missing
    with, without      runs with the causes, and with one left out
    alone, after_all   runs of the test alone, and after all earlier tests
    command            the words of a command that shows it, or null
    runs               how many runs this test took

Examples:
  testsuspect find pytest tests/unit
  testsuspect find --test 'keeps the session' npx vitest run
  testsuspect find --shuffle 20 bundle exec rspec
  testsuspect find --reset 'git clean -fdq var' vendor/bin/phpunit
  ls test/*.bats | testsuspect find --tests - --test test/login.bats bats {}";

const RUN_HELP: &str = "\
For Jest, Vitest and pytest, which cannot be told an order of files or tests by
their own options. The names are those that find prints.

Exit codes:
  0  the runner succeeded
  1  the runner failed

Example:
  testsuspect run --test 'a.test.js > saves' --test 'b.test.js > loads' npx jest";

/// Finds which test makes another test fail, and tells a real order dependency from plain randomness
#[derive(Debug, Parser)]
#[command(name = "testsuspect", version, after_help = HELP)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run a test suite and find out why tests fail in it
    #[command(after_help = FIND_HELP)]
    Find(Find),
    /// Run chosen tests in the given order, one after the other
    #[command(after_help = RUN_HELP)]
    Run(Run),
    /// Print the completion script for a shell
    Completions { shell: clap_complete::Shell },
    /// Print the manual page of the program or of one command
    Man { command: Option<Page> },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Page {
    Find,
    Run,
}

#[derive(Debug, Args)]
struct Find {
    /// Explain this test only, by its name or a part of it. Also for a test that
    /// passes in the suite and fails alone
    #[arg(long, short, value_name = "TEST")]
    test: Vec<String>,
    /// The runner that the command starts, when the command does not tell
    #[arg(long, short, value_name = "NAME")]
    runner: Option<Kind>,
    /// Try up to this many random orders when no test fails
    #[arg(
        long,
        value_name = "NUMBER",
        default_value_t = 0,
        conflicts_with = "test"
    )]
    shuffle: u32,
    /// Run this shell command before every run, to put back what tests leave behind.
    /// What it starts in the background is ended before the run
    #[arg(long, value_name = "COMMAND")]
    reset: Option<String>,
    /// Stop after this many runs for one test, besides those of the whole suite
    #[arg(long, value_name = "NUMBER", default_value_t = 200, value_parser = clap::value_parser!(u32).range(10..))]
    max_runs: u32,
    /// Take a run for hung after this many seconds without output, or without a test
    /// that starts or ends. With --tests also after ten times as long altogether
    #[arg(long, value_name = "SECONDS", default_value_t = 300, value_parser = clap::value_parser!(u64).range(1..))]
    timeout: u64,
    /// For any other runner: a file with one test per line, in the order of the
    /// suite. - reads standard input
    #[arg(long, value_name = "FILE", requires = "test", conflicts_with_all = ["runner", "shuffle"])]
    tests: Option<PathBuf>,
    #[arg(
        long,
        help = "For any other runner: the JUnit XML file that it writes, or the directory of such files",
        value_name = "PATH",
        requires = "tests"
    )]
    junit: Option<PathBuf>,
    /// Write one JSON document
    #[arg(long)]
    json: bool,
    /// Write only errors to stderr
    #[arg(long, short, conflicts_with = "verbose")]
    quiet: bool,
    /// Tell about every run on stderr
    #[arg(long, short)]
    verbose: bool,
    /// The command that runs the suite, with its own options
    #[arg(required = true, trailing_var_arg = true)]
    command: Vec<String>,
}

#[derive(Debug, Args)]
struct Run {
    /// A test to run, by its full name. Repeat it for more, in order
    #[arg(long, short, value_name = "TEST", required = true)]
    test: Vec<String>,
    /// The runner that the command starts, when the command does not tell
    #[arg(long, short, value_name = "NAME")]
    runner: Option<Kind>,
    /// The command that runs the suite, with its own options
    #[arg(required = true, trailing_var_arg = true)]
    command: Vec<String>,
}

/// Runs the program with the arguments of the process.
pub fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return explain(&error),
    };
    let result = match cli.command {
        Command::Find(find) => run_find(&find),
        Command::Run(run) => run_run(&run),
        Command::Completions { shell } => print(&completions(shell)),
        Command::Man { command } => manual(command).and_then(|page| print(&page)),
    };
    ExitCode::from(result.unwrap_or_else(|problem| match problem {
        Problem::Output(error) if error.kind() == io::ErrorKind::BrokenPipe => NOTHING,
        Problem::Output(error) => {
            complain(&format!("cannot write the output: {error}"));
            UNFINISHED
        }
        Problem::Usage(message) => {
            complain(&message);
            WRONG_USAGE
        }
        Problem::Stop(Stop::Process(Failure::Interrupted(signal))) => KILLED_BY_SIGNAL + signal,
        Problem::Stop(stop) => {
            complain(&stop);
            UNFINISHED
        }
    }))
}

enum Problem {
    Usage(String),
    Stop(Stop),
    Output(io::Error),
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        Self::Output(error)
    }
}

impl From<Stop> for Problem {
    fn from(stop: Stop) -> Self {
        Self::Stop(stop)
    }
}

/// Prints help and version to stdout, and wrong usage to stderr with the usage
/// line, which the parser leaves out for some errors.
fn explain(error: &clap::Error) -> ExitCode {
    let message = error.to_string();
    if !error.use_stderr() {
        return match io::stdout().write_all(message.as_bytes()) {
            Err(error) if error.kind() != io::ErrorKind::BrokenPipe => ExitCode::from(UNFINISHED),
            _ => ExitCode::SUCCESS,
        };
    }
    let mut stderr = io::stderr();
    let _ = stderr.write_all(message.as_bytes());
    if !message.contains("Usage: ") {
        let _ = writeln!(stderr, "\n{}", usage());
    }
    ExitCode::from(WRONG_USAGE)
}

/// The usage line of the command that was given, or of the program.
fn usage() -> clap::builder::StyledStr {
    let mut program = Cli::command();
    program.build();
    let name = std::env::args_os().nth(1).unwrap_or_default();
    match program.find_subcommand_mut(name) {
        Some(command) => command.render_usage(),
        None => program.render_usage(),
    }
}

/// Writes a message to stderr. There is nowhere to report a failure to do so.
fn complain(message: &impl Display) {
    let _ = writeln!(io::stderr(), "testsuspect: {message}");
}

fn print(content: &[u8]) -> Result<u8, Problem> {
    io::stdout().write_all(content)?;
    Ok(NOTHING)
}

fn completions(shell: clap_complete::Shell) -> Vec<u8> {
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut Cli::command(), "testsuspect", &mut script);
    script
}

fn manual(page: Option<Page>) -> Result<Vec<u8>, Problem> {
    let mut program = Cli::command().disable_help_subcommand(true);
    program.build();
    let name = match page {
        None => None,
        Some(Page::Find) => Some("find"),
        Some(Page::Run) => Some("run"),
    };
    let command = match name.and_then(|name| program.find_subcommand(name)) {
        Some(command) => command.clone(),
        None => program,
    };
    let mut page = Vec::new();
    clap_mangen::Man::new(command).render(&mut page)?;
    Ok(page)
}

fn detect(runner: Option<Kind>, command: &[String]) -> Result<(Kind, usize), Problem> {
    let found = Kind::detect(command);
    match runner {
        None => found.ok_or_else(|| {
            Problem::Usage(
                "cannot tell which test runner this command starts. Name it with --runner, or \
                 give --tests and write {} in the command where the tests go"
                    .into(),
            )
        }),
        Some(runner) => {
            let last = found
                .filter(|(kind, _)| *kind == runner)
                .map(|(_, last)| last)
                // Another program starts the runner, and passes on what follows a --.
                .or_else(|| command.iter().position(|word| word == "--"))
                .unwrap_or(command.len() - 1);
            Ok((runner, last))
        }
    }
}

fn run_find(find: &Find) -> Result<u8, Problem> {
    let interrupt = Interrupt::listen()?;
    let status = Status::start(!find.quiet && !find.verbose);
    let mut notify = |notice: Notice<'_>| match notice {
        Notice::Begin { run, what } => status.show(format!("run {run}: {}", printable(what))),
        Notice::End {
            run,
            what,
            came,
            elapsed,
        } => {
            if find.verbose {
                let elapsed = elapsed.as_secs_f64();
                let line = format!("run {run}, {elapsed:.1} s: {what}: {came}");
                complain(&printable(&line));
            }
        }
        Notice::Note(note) => {
            if !find.quiet {
                status.write(|| complain(&note));
            }
        }
    };
    let inspection = if let Some(tests) = &find.tests {
        let custom = custom(find, tests)?;
        let [subject] = &find.test[..] else {
            return Err(Problem::Usage("--tests takes exactly one --test".into()));
        };
        if !custom.tests.contains(subject) {
            return Err(Problem::Usage(format!(
                "{subject} is not in the list of tests"
            )));
        }
        let mut lab = lab(find, false, Signs::Unknown, &interrupt, &mut notify)?;
        let inspection = inspect_custom(&mut lab, &custom, subject, find.max_runs)?;
        for finding in inspection.findings.iter().filter(|_| !find.json) {
            status.write(|| report::text(&mut io::stdout().lock(), finding, inspection.setting))?;
        }
        inspection
    } else {
        let (kind, last) = detect(find.runner, &find.command)?;
        let mut runner = kind.runner(&find.command, last);
        let choice = Choice {
            tests: find.test.clone(),
            shuffles: find.shuffle,
            most_runs: find.max_runs,
            again: again(find),
        };
        if find.shuffle > 0 && !runner.can_shuffle() {
            return Err(Problem::Usage(format!(
                "{} cannot run its tests in another order",
                kind.name()
            )));
        }
        let mut lab = lab(
            find,
            runner.joins_output(),
            runner.signs(),
            &interrupt,
            &mut notify,
        )?;
        let mut written = Ok(());
        let mut is_first = true;
        let inspection = inspect(&mut lab, &mut *runner, &choice, |finding, setting| {
            if !find.json {
                written = status.write(|| {
                    let mut out = io::stdout().lock();
                    if !std::mem::take(&mut is_first) {
                        writeln!(out)?;
                    }
                    report::text(&mut out, finding, setting)
                });
            }
            written.is_ok()
        })?;
        written?;
        inspection
    };
    drop(status);
    if find.json {
        let name = match find.tests {
            Some(_) => "other",
            None => detect(find.runner, &find.command)?.0.name(),
        };
        report::json(&mut io::stdout().lock(), &inspection, name)?;
    }
    if !find.quiet {
        summary(&inspection);
    }
    Ok(code(&inspection))
}

/// The start and the end of a call of `run`, around the tests.
fn again(find: &Find) -> (Vec<String>, Vec<String>) {
    let mut start = vec!["testsuspect".to_owned(), "run".to_owned()];
    if let Some(name) = find.runner.and_then(|runner| runner.to_possible_value()) {
        start.extend(["--runner".to_owned(), name.get_name().to_owned()]);
    }
    (start, [&["--".to_owned()], &find.command[..]].concat())
}

fn lab<'a>(
    find: &Find,
    joins_output: bool,
    signs: Signs,
    interrupt: &'a Interrupt,
    notify: &'a mut dyn FnMut(Notice<'_>),
) -> Result<Lab<'a>, Stop> {
    let limit = Duration::from_secs(find.timeout);
    Lab::new(
        joins_output,
        signs,
        limit,
        find.reset.clone(),
        interrupt,
        notify,
    )
}

fn custom(find: &Find, tests: &PathBuf) -> Result<Custom, Problem> {
    let template =
        Template::parse(&find.command).map_err(|error| Problem::Usage(error.to_string()))?;
    let mut list = Vec::new();
    let read = if tests.as_os_str() == "-" {
        io::stdin().read_to_end(&mut list).map(|_| ())
    } else {
        fs::read(tests).map(|content| list = content)
    };
    read.map_err(|error| Problem::Usage(format!("cannot read {}: {error}", tests.display())))?;
    let list = String::from_utf8(list)
        .map_err(|_| Problem::Usage(format!("{} is not UTF-8", tests.display())))?;
    let mut tests: Vec<String> = Vec::new();
    for line in list.lines().map(str::trim).filter(|line| !line.is_empty()) {
        tests.push(line.to_owned());
    }
    let mut seen = std::collections::HashSet::new();
    tests.retain(|test| seen.insert(test.clone()));
    Ok(Custom {
        template,
        tests,
        junit: find.junit.clone(),
    })
}

fn summary(inspection: &Inspection) {
    let tests = plural(inspection.tests, "test");
    let runs = plural(inspection.runs, "run");
    if inspection.findings.is_empty() {
        complain(&format!("no test fails: {tests}, {runs}"));
    } else {
        complain(&format!("{tests}, {runs}"));
    }
}

fn code(inspection: &Inspection) -> u8 {
    let is_open =
        |verdict: &Verdict| matches!(verdict, Verdict::Unseen { .. } | Verdict::Unsure { .. });
    let mut findings = inspection.findings.iter();
    let is_fine = |outcome: Outcome, verdict: &Verdict| {
        outcome == Outcome::Passed && matches!(verdict, Verdict::Always(_))
    };
    if findings.clone().any(|finding| is_open(&finding.verdict)) {
        UNFINISHED
    } else if findings.all(|finding| is_fine(finding.outcome, &finding.verdict)) {
        NOTHING
    } else {
        FOUND
    }
}

fn run_run(run: &Run) -> Result<u8, Problem> {
    let (kind, last) = detect(run.runner, &run.command)?;
    let runner = kind.runner(&run.command, last);
    let interrupt = Interrupt::listen()?;
    let directory = tempfile::Builder::new().prefix("testsuspect-").tempdir()?;
    let path = directory.path().canonicalize()?;
    let workspace = Workspace::new(&path, runner.joins_output());
    runner.install(&workspace)?;
    let tests: Vec<Test> = run.test.iter().map(|test| runner.parse(test)).collect();
    let tests: Vec<&Test> = tests.iter().collect();
    let suite = Suite::default();
    let words = match runner.order() {
        Order::Fixed => runner.plain(&suite, &tests),
        Order::Tests | Order::Files => None,
    };
    let call = match words {
        Some(words) => Call {
            words,
            ..Call::default()
        },
        None => runner.only(&workspace, &suite, &tests),
    };
    for (path, content) in &call.inputs {
        fs::write(path, content)?;
    }
    let mut command = Process::new(&call.words[0]);
    command.args(&call.words[1..]);
    command.envs(call.environment.iter().map(|(name, value)| (name, value)));
    let ran = process::show(&mut command, &interrupt).map_err(Stop::Process)?;
    Ok(match ran.end {
        End::Exited(status) if status.success() => NOTHING,
        _ => FOUND,
    })
}
