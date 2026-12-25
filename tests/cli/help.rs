use crate::common::Project;

#[test]
fn prints_the_version() {
    let run = Project::new(&[]).run(&["--version"]);
    assert_eq!(
        run.stdout,
        format!("testsuspect {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(run.code, Some(0));
}

#[test]
fn help_describes_every_option() {
    let project = Project::new(&[]);
    for (name, arguments) in [
        ("program", &["--help"][..]),
        ("find", &["find", "--help"]),
        ("run", &["run", "--help"]),
    ] {
        let mut command = project.command(arguments);
        let output = command.env("COLUMNS", "80").output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        insta::assert_snapshot!(name, String::from_utf8(output.stdout).unwrap());
    }
}

#[test]
fn prints_completions_and_manual_pages() {
    let project = Project::new(&[]);
    for (arguments, expected) in [
        (&["completions", "bash"][..], "--max-runs"),
        (&["completions", "zsh"], "--max-runs"),
        (&["completions", "fish"], "max-runs"),
        (&["man"], "testsuspect"),
        (&["man", "find"], "max\\-runs"),
        (&["man", "run"], "runner"),
    ] {
        let run = project.run(arguments);
        assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
        assert!(
            run.stdout.contains(expected),
            "{arguments:?}: {}",
            run.stdout
        );
    }
}

#[test]
fn run_takes_a_known_runner() {
    let run = Project::new(&[]).run(&["run", "--test", "a", "true"]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("cannot tell which test runner"));
}
