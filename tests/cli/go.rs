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
        // With more, Go now and then changes the order of parallel tests.
        project.set("GOMAXPROCS", "1");
        let found = project.find(&["--timeout", "8", "--test", test, "go", "test", "."]);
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

#[test]
fn an_interrupted_search_tells_what_it_knows() {
    if !has_go() {
        return;
    }
    let project = project();
    let list = "func TestF#(t *testing.T) {}\n";
    let source = SOURCE.replace("import (", "import (\n\t\"syscall\"");
    let source = source.replace(
        "func TestAfterLate",
        &format!("{}func TestAfterLate", crate::common::numbered(3, list)),
    );
    // The third run of the subject alone is the first of the proof.
    let stops = "dirty {\n\t\t\tcount, _ := os.ReadFile(\"count\")\n\t\t\tos.WriteFile(\"count\", append(count, 'x'), 0o644)\n\
                 \t\t\tif len(count) == 4 {\n\t\t\t\tsyscall.Kill(PARENT, syscall.SIGINT)\n\t\t\t\ttime.Sleep(time.Minute)\n\t\t\t}";
    let source = source.replacen("dirty {", stops, 1);
    let source = source.replace("PARENT", "parent()");
    let source = source
        + "\nfunc parent() int {\n\ttext, _ := os.ReadFile(\"parent\")\n\tnumber := 0\n\tfor _, digit := range text {\n\t\tnumber = number*10 + int(digit-'0')\n\t}\n\treturn number\n}\n";
    project.write("a_test.go", &source);
    let mut command = project.command(&["find", "--test", "Victim", "go", "test", "."]);
    command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let child = command.spawn().unwrap();
    project.write("parent", &child.id().to_string());
    let output = child.wait_with_output().unwrap();
    let errors = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(130), "{errors}");
    assert!(
        errors.contains("stopped. So far example.com/a TestVictim failed after 1 test: example.com/a TestPollutes"),
        "{errors}"
    );
}

#[test]
fn go_that_fails_without_a_failed_test_is_an_error() {
    if !has_go() {
        return;
    }
    let project = Project::new(&[
        ("go.mod", "module example.com/a\n\ngo 1.21\n"),
        (
            "a_test.go",
            "package a\n\nimport (\n\t\"os\"\n\t\"testing\"\n)\n\nfunc TestA(t *testing.T) {}\n\
             func TestMain(m *testing.M) {\n\tm.Run()\n\tos.Exit(1)\n}\n",
        ),
    ]);
    let run = project.run(&["find", "go", "test", "."]);
    assert_eq!((run.code, run.stdout.as_str()), (Some(3), ""));
    assert!(run.stderr.contains("but none of its 1 test did"), "{run:?}");
}

#[test]
fn go_that_hangs_and_prints_is_stopped() {
    if !has_go() {
        return;
    }
    let project = Project::new(&[
        ("go.mod", "module example.com/a\n\ngo 1.21\n"),
        (
            "a_test.go",
            "package a\n\nimport (\n\t\"fmt\"\n\t\"testing\"\n\t\"time\"\n)\n\nvar dirty bool\n\n\
             func TestA(t *testing.T) { dirty = true }\nfunc TestZ(t *testing.T) {\n\tfor dirty {\n\t\t\
             fmt.Println(\"waiting\")\n\t\ttime.Sleep(100 * time.Millisecond)\n\t}\n}\n",
        ),
    ]);
    let found = project.find(&["--timeout", "8", "go", "test", "."]);
    assert_eq!(
        found.lines(),
        ["example.com/a TestZ hung: caused, example.com/a TestA"]
    );
}
