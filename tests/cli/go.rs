use std::process::Command;

use crate::common::Project;

fn has_go() -> bool {
    let found = Command::new("go").arg("version").output().is_ok();
    assert!(
        found || std::env::var_os("CI").is_none() || !cfg!(target_os = "linux"),
        "go is not installed"
    );
    found
}

const SOURCE: &str = r#"package a

import (
	"os"
	"testing"
	"time"
)

var dirty, late bool

func TestA(t *testing.T) {}
func TestPollutes(t *testing.T) { dirty = true }
func TestLate(t *testing.T) { t.Parallel(); late = true }
func TestVictim(t *testing.T) {
	t.Run("part one", func(t *testing.T) {
		if dirty {
			t.Fatal("dirty")
		}
	})
}
func TestSkipped(t *testing.T) { t.Skip() }
func TestCrash(t *testing.T) {
	if dirty && os.Getenv("CRASH") != "" {
		os.Exit(3)
	}
}
func TestHang(t *testing.T) {
	if dirty && os.Getenv("HANG") != "" {
		time.Sleep(time.Hour)
	}
}
func TestAfterLate(t *testing.T) {
	t.Parallel()
	if late && os.Getenv("LATE") != "" {
		t.Error("late")
	}
}
"#;

fn project() -> Project {
    Project::new(&[
        ("go.mod", "module example.com/a\n\ngo 1.21\n"),
        ("a_test.go", SOURCE),
        (
            "b/b_test.go",
            "package b\n\nimport \"testing\"\n\nfunc TestB(t *testing.T) {}\n",
        ),
    ])
}

#[test]
fn go_shows_a_polluter_in_the_package() {
    if !has_go() {
        return;
    }
    let project = project();
    let found = project.find(&["go", "test", "-timeout", "60s", "-v", "./..."]);
    assert_eq!(
        found.lines(),
        ["example.com/a TestVictim failed: caused, example.com/a TestPollutes"]
    );
    assert_eq!(found.document["tests"], 8);
    assert_eq!(
        found.command(),
        [
            "go",
            "test",
            "-timeout=60s",
            "-count=1",
            "-run=^(TestPollutes|TestVictim)$",
            "example.com/a"
        ]
    );
}

#[test]
fn go_explains_crashes_hangs_and_parallel_tests() {
    if !has_go() {
        return;
    }
    for (name, test, outcome, cause) in [
        ("CRASH", "TestCrash", "crashed", "TestPollutes"),
        ("HANG", "TestHang", "hung", "TestPollutes"),
        ("LATE", "TestAfterLate", "failed", "TestLate"),
    ] {
        let mut project = project();
        // The first run also builds, without a sign of progress.
        project.find(&["go", "test", "-run=TestA$", "."]);
        project.set(name, "1");
        let found = project.find(&["--timeout", "5", "--test", test, "go", "test", "."]);
        assert_eq!(
            found.lines(),
            [format!(
                "example.com/a {test} {outcome}: caused, example.com/a {cause}"
            )]
        );
    }
}

#[test]
fn go_repeats_a_shuffled_order() {
    if !has_go() {
        return;
    }
    let project = Project::new(&[
        ("go.mod", "module example.com/a\n\ngo 1.21\n"),
        (
            "a_test.go",
            "package a\n\nimport \"testing\"\n\nvar dirty bool\n\nfunc TestVictim(t *testing.T) {\n\t\
             if dirty {\n\t\tt.Fatal(\"dirty\")\n\t}\n}\nfunc TestPollutes(t *testing.T) { dirty = true }\n",
        ),
    ]);
    let found = project.find(&["--shuffle", "30", "go", "test"]);
    assert_eq!(
        found.lines(),
        ["example.com/a TestVictim failed: caused, example.com/a TestPollutes"]
    );
    let command = found.command();
    assert!(
        command.iter().any(|word| word.starts_with("-shuffle=")),
        "{command:?}"
    );
}

#[test]
fn go_that_does_not_build_is_an_error() {
    if !has_go() {
        return;
    }
    let project = project();
    project.write("b/b_test.go", "package b\nfunc");
    let run = project.run(&["find", "go", "test", "./b"]);
    assert_eq!(run.code, Some(3));
    assert!(run.stderr.contains("b_test.go:2"), "{}", run.stderr);
    assert!(!run.stderr.contains("\"Action\""), "{}", run.stderr);
}
