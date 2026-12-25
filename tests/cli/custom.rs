use std::io::Write;
use std::process::Stdio;

use crate::common::{Project, Run};

/// Runs scripts in one shell, so that a variable stays between them.
const RUNNER: &str =
    "status=0\nfor test in \"$@\"; do . \"./$test\" || status=1; done\nexit $status\n";

fn project() -> Project {
    let project = Project::new(&[
        ("runner", RUNNER),
        ("t/b", "dirty=1"),
        ("t/victim", "test -z \"$dirty\""),
        ("t/needs", "test -n \"$dirty\""),
        ("t/broken", "false"),
        ("list", "t/a\nt/b\nt/c\nt/d\nt/victim\n"),
    ]);
    for name in ["a", "c", "d", "it's $HOME"] {
        project.write(&format!("t/{name}"), ":");
    }
    project
}

const FIND: [&str; 6] = ["find", "--tests", "list", "--test", "t/victim", "--"];

#[test]
fn any_command_with_a_place_for_the_tests_will_do() {
    let project = project();
    let run = project.run(&[
        "find", "--tests", "list", "--test", "t/victim", "sh", "runner", "{}",
    ]);
    assert_eq!(
        run.stdout,
        "t/victim fails after t/b\n\n  with       failed in 3 of 3 runs\n  \
         without    failed in 0 of 5 runs\n  show it    sh runner t/b t/victim\n"
    );
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.starts_with("testsuspect: 5 tests, "),
        "{}",
        run.stderr
    );
}

#[test]
fn the_places_take_every_form() {
    let project = project();
    let split = "sh runner $(echo $0 | tr , ' ')";
    let read = "sh runner $(cat $0)";
    for command in [
        &["sh", "-c", split, "{,}"][..],
        &["sh", "-c", read, "{file}"],
    ] {
        let run = project.run(&[&FIND, command].concat());
        assert!(
            run.stdout.starts_with("t/victim fails after t/b\n"),
            "{run:?}"
        );
        assert_eq!(run.stdout.contains("show it"), command[3] == "{,}");
    }
}

#[test]
fn reads_the_list_from_standard_input() {
    let project = project();
    let mut command = project.command(&[
        "find", "--json", "--tests", "-", "--test", "t/needs", "sh", "runner", "{}",
    ]);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(b"t/a\n\nt/it's $HOME\nt/b\nt/b\nt/needs\n")
        .unwrap();
    drop(stdin);
    let run = Run::from(child.wait_with_output().unwrap());
    assert_eq!(run.code, Some(1));
    assert!(
        run.stdout.contains("\"causes\":[\"t/b\"]"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("\"outcome\":\"passed\""));
    assert!(run.stdout.contains("\"tests\":4"));
}

#[test]
fn an_exit_code_that_other_tests_decide_is_refused() {
    let project = project();
    project.write("list", "t/a\nt/broken\nt/victim\n");
    let run = project.run(&[&FIND[..], &["sh", "runner", "{}"]].concat());
    assert_eq!((run.code, run.stdout.as_str()), (Some(3), ""));
    assert!(
        run.stderr
            .contains("the other tests fail without t/victim too"),
        "{}",
        run.stderr
    );

    // Fails only without the first test, which the whole list does not show.
    project.write(
        "t/later",
        "test -n \"$ready\"; ok=$?; dirty=$ok; [ $ok = 0 ]",
    );
    project.write("t/a", "ready=1");
    project.write("t/b", "dirty=1");
    project.write("list", "t/a\nt/later\nt/b\nt/victim\n");
    let run = project.run(&[&FIND[..], &["sh", "runner", "{}"]].concat());
    assert!(
        run.stdout.starts_with("t/victim fails after t/b\n"),
        "{run:?}"
    );
}

const JUNIT: &str = "\
out=$1; shift
{
  echo '<testsuites><testsuite>'
  for test in \"$@\"; do
    echo \"<testcase classname='$test' name='one'/><testcase classname='$test' name='x'><skipped/></testcase>\"
    . ./$test || echo \"<testcase classname='$test' name='two'><failure message='&lt;$test&gt; failed'>x</failure></testcase>\"
  done
  echo '</testsuite></testsuites>'
} > $out/all.xml
";

#[test]
fn results_in_xml_tell_the_tests_apart() {
    let project = project();
    project.write("junit", JUNIT);
    project.write(
        "out/old.xml",
        "<testsuites><testcase name='old'><error/></testcase></testsuites>",
    );
    project.write("t/victim", "test -z \"$dirty\" || test one = two");
    project.write("list", "t/a\nt/broken\nt/b\nt/victim\n");
    let run = project.run(&[
        "find", "--tests", "list", "--test", "t/victim", "--junit", "out", "sh", "junit", "out",
        "{}",
    ]);
    // The case that fails is no case when it passes, so the first run does not know it.
    assert_eq!(run.code, Some(0), "{run:?}");
    let named = JUNIT.replace(
        ". ./$test ||",
        ". ./$test && echo \"<testcase classname='$test' name='two'/>\" ||",
    );
    project.write("junit", &named);
    let run = project.run(&[
        "find", "--tests", "list", "--test", "t/victim", "--junit", "out", "sh", "junit", "out",
        "{}",
    ]);
    assert!(
        run.stdout.starts_with("t/victim fails after t/b\n"),
        "{run:?}"
    );
    assert!(
        run.stdout.contains("error      <t/victim> failed\n"),
        "{run:?}"
    );
}

#[test]
fn wrong_calls_say_what_is_wrong() {
    let project = project();
    for (arguments, code, message) in [
        (
            &["find", "sh", "runner"][..],
            2,
            "cannot tell which test runner",
        ),
        (&["find", "--tests", "list", "sh"], 2, "--test"),
        (
            &["find", "--tests", "list", "--test", "t/a", "sh"],
            2,
            "has no place for the tests",
        ),
        (
            &["find", "--tests", "list", "--test", "x", "sh", "{}"],
            2,
            "x is not in the list",
        ),
        (
            &["find", "--tests", "none", "--test", "x", "sh", "{}"],
            2,
            "cannot read none",
        ),
        (
            &[
                "find", "--tests", "list", "--test", "a", "-t", "b", "sh", "{}",
            ],
            2,
            "exactly one",
        ),
        (
            &["find", "--tests", "list", "--test", "t/a", "./no", "{}"],
            3,
            "cannot start ./no",
        ),
        (
            &[
                "find", "--tests", "list", "--test", "t/a", "sh", "-c", "no-such", "{}",
            ],
            3,
            "127",
        ),
        (
            &["find", "--runner", "pytest", "./no"],
            3,
            "cannot start ./no",
        ),
        (
            &["find", "--runner", "pytest", "true"],
            3,
            "ran no tests that it reported",
        ),
        (
            &["find", "--reset", "exit 7", "-r", "pytest", "true"],
            3,
            "--reset failed with exit code 7",
        ),
        (&["find"], 2, "Usage: testsuspect find"),
        (&["find", "--jsons", "pytest"], 2, "'--json'"),
        (&["run", "--test", "a", "--nope", "pytest"], 2, "--nope"),
        (&["nonsense"], 2, "Usage: testsuspect"),
        (&["find", "--max-runs", "3", "pytest"], 2, "3 is not in"),
    ] {
        let run = project.run(arguments);
        assert_eq!(run.code, Some(code), "{arguments:?}: {run:?}");
        assert!(
            run.stderr.contains(message),
            "{arguments:?}: {}",
            run.stderr
        );
        assert_eq!(run.stdout, "");
    }
}

#[test]
fn a_run_without_results_for_the_test_is_an_error() {
    let project = project();
    let run = project.run(&[&FIND[..], &["sh", "-c", "echo '<x' > $0", "{junit}", "{}"]].concat());
    assert_eq!(run.code, Some(3));
    assert!(
        run.stderr.contains("no results of t/victim"),
        "{}",
        run.stderr
    );
}

#[test]
fn verbose_tells_about_every_run() {
    let project = project();
    let run = project.run(&[
        "find",
        "--verbose",
        "--tests",
        "list",
        "--test",
        "t/victim",
        "sh",
        "runner",
        "{}",
    ]);
    assert!(
        run.stderr.contains("t/victim alone: passed\n"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("t/victim after 4 tests: failed\n"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("4 tests without t/victim: passed\n"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_word_is_repeated_for_every_test() {
    let project = project();
    let strip = "for word do shift; set -- \"$@\" \"${word#--only=}\"; done; . ./runner";
    let run = project.run(&[&FIND[..], &["sh", "-c", strip, "x", "--only={}"]].concat());
    assert!(
        run.stdout.starts_with("t/victim fails after t/b\n"),
        "{run:?}"
    );
    assert!(
        run.stdout.contains("x --only=t/b --only=t/victim\n"),
        "{run:?}"
    );
}

#[test]
fn a_file_left_behind_shows_against_the_first_runs_alone() {
    let project = project();
    project.write("t/b", ": > left");
    project.write("t/victim", "test ! -e left");
    let run = project.run(&[&FIND[..], &["sh", "runner", "{}"]].concat());
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(
        run.stdout
            .contains("something that stays behind between runs"),
        "{run:?}"
    );
    assert!(
        run.stdout
            .contains("at first   alone failed in 0 of 2 runs"),
        "{run:?}"
    );
}

#[test]
fn a_run_that_only_prints_ends_at_ten_times_the_timeout() {
    let project = project();
    project.write(
        "t/victim",
        "while [ -n \"$dirty\" ]; do echo waiting; sleep 0.1; done",
    );
    let run = project.run(&[
        "find",
        "--timeout",
        "1",
        "--max-runs",
        "10",
        "--tests",
        "list",
        "--test",
        "t/victim",
        "--json",
        "sh",
        "runner",
        "{}",
    ]);
    assert!(run.stdout.contains("\"outcome\":\"hung\""), "{run:?}");
}

#[test]
fn a_reset_that_leaves_a_process_behind_is_told_once() {
    let project = project();
    let run = project.run(&[
        "find",
        "--reset",
        "sleep 300 &",
        "--tests",
        "list",
        "--test",
        "t/victim",
        "sh",
        "runner",
        "{}",
    ]);
    assert_eq!(
        run.stderr.matches("--reset left processes behind").count(),
        1,
        "{run:?}"
    );
    assert!(
        run.stdout.starts_with("t/victim fails after t/b\n"),
        "{run:?}"
    );
}
