use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::common::Project;

fn is_alive(process: &str) -> bool {
    Command::new("kill")
        .args(["-0", process])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

fn wait_for(what: &str, mut is_so: impl FnMut() -> bool) {
    let begun = Instant::now();
    while !is_so() {
        assert!(
            begun.elapsed() < Duration::from_secs(20),
            "waited too long until {what}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A runner that starts another process, writes the numbers of both, and waits.
fn start(script: &str) -> (Project, Child, Vec<String>) {
    let project = Project::new(&[("runner", script), ("list", "a\nb\n")]);
    std::fs::create_dir(project.path("tmp")).unwrap();
    let mut command = project.command(&[
        "find", "--tests", "list", "--test", "b", "sh", "runner", "{}",
    ]);
    command
        .env("TMPDIR", project.path("tmp"))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let child = command.spawn().unwrap();
    let numbers = || std::fs::read_to_string(project.path("numbers")).unwrap_or_default();
    wait_for("the runner started", || numbers().lines().count() == 2);
    let numbers = numbers().lines().map(ToOwned::to_owned).collect();
    (project, child, numbers)
}

const WAITS: &str = "sleep 600 & echo $! > new; echo $$ >> new; mv new numbers; wait\n";
const IGNORES: &str = "trap '' INT TERM; sh -c \"trap '' INT TERM; while :; do sleep 1; done\" & \
                       echo $! > new; echo $$ >> new; mv new numbers; while :; do sleep 1; done\n";

#[test]
fn a_signal_ends_everything_that_was_started() {
    for (signal, code) in [("INT", 130), ("TERM", 143), ("HUP", 129)] {
        let (project, mut child, numbers) = start(WAITS);
        let sent = Command::new("kill")
            .args([&format!("-{signal}"), &child.id().to_string()])
            .status();
        assert!(sent.unwrap().success());
        assert_eq!(child.wait().unwrap().code(), Some(code));
        for number in &numbers {
            assert!(!is_alive(number), "{number} is alive after {signal}");
        }
        let left = std::fs::read_dir(project.path("tmp")).unwrap().count();
        assert_eq!(left, 0, "files stay behind after {signal}");
    }
}

#[test]
fn a_second_signal_ends_a_runner_that_ignores_the_first() {
    let (_project, mut child, numbers) = start(IGNORES);
    let kill = || {
        Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status()
            .unwrap()
    };
    assert!(kill().success());
    std::thread::sleep(Duration::from_millis(300));
    let begun = Instant::now();
    assert!(kill().success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    assert!(
        begun.elapsed() < Duration::from_secs(2),
        "{:?}",
        begun.elapsed()
    );
    for number in &numbers {
        assert!(!is_alive(number), "{number} is alive");
    }
}

#[test]
fn processes_that_a_run_leaves_behind_are_ended_and_told_once() {
    let project = Project::new(&[
        ("runner", "sleep 600 & echo $! >> numbers\n"),
        ("list", "a\nb\n"),
    ]);
    let mut command = project.command(&[
        "find", "--tests", "list", "--test", "b", "sh", "runner", "{}",
    ]);
    let mut child = command
        .stderr(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let errors = BufReader::new(child.stderr.take().unwrap());
    let told = errors
        .lines()
        .filter(|line| line.as_ref().unwrap().contains("processes behind"));
    assert_eq!(told.count(), 1);
    assert_eq!(child.wait().unwrap().code(), Some(0));
    let numbers = std::fs::read_to_string(project.path("numbers")).unwrap();
    assert!(numbers.lines().count() > 3);
    for number in numbers.lines() {
        assert!(!is_alive(number), "{number} is alive");
    }
}

#[test]
fn a_closed_pipe_is_the_end_of_output() {
    let project = Project::new(&[
        ("runner", "case \"$*\" in *b*) exit 1;; esac"),
        ("list", "a\nb\n"),
    ]);
    let script = format!(
        "{} find -q --tests list --test b sh runner {{}} | true; echo ${{PIPESTATUS[0]}}",
        crate::common::BINARY
    );
    let mut command = Command::new("bash");
    command.current_dir(project.path("")).args(["-c", &script]);
    let output = command.output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
}
