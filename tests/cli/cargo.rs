use crate::common::Project;

const MANIFEST: &str =
    "[package]\nname = \"some-suite\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const SOURCE: &str = r#"
#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    static DIRTY: AtomicBool = AtomicBool::new(false);

    #[test]
    fn a() {
        println!("said");
    }
    #[test]
    fn b_pollutes() {
        DIRTY.store(true, SeqCst);
    }
    #[test]
    #[ignore]
    fn c_ignored() {}
    #[test]
    fn d_victim() {
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!DIRTY.load(SeqCst), "it is dirty");
    }
    #[test]
    #[should_panic]
    fn e_panics() {
        panic!();
    }
    #[test]
    fn f_crashes() {
        if DIRTY.load(SeqCst) && std::env::var("CRASH").is_ok() {
            let id = std::process::id().to_string();
            std::process::Command::new("kill").args(["-9", &id]).status().unwrap();
        }
    }
}
"#;

pub(crate) fn project() -> Project {
    Project::new(&[
        ("Cargo.toml", MANIFEST),
        ("src/lib.rs", SOURCE),
        (
            "src/bin/some-tool.rs",
            "fn main() {}\n#[test]\nfn d_victim() {}\n",
        ),
        ("tests/whole.rs", "#[test]\nfn a() {}\n#[test]\nfn b() {}\n"),
    ])
}

#[test]
fn cargo_shows_a_polluter_in_the_program() {
    let project = project();
    let found = project.find(&["cargo", "test", "--", "--test-threads", "1"]);
    assert_eq!(
        found.lines(),
        ["some_suite tests::d_victim failed: caused, some_suite tests::b_pollutes"]
    );
    assert!(
        found.finding()["message"]
            .as_str()
            .unwrap()
            .contains("it is dirty")
    );
    assert_eq!(
        found.command(),
        [
            "cargo",
            "test",
            "-p",
            "some-suite",
            "--lib",
            "--",
            "--test-threads=1",
            "--exact",
            "tests::b_pollutes",
            "tests::d_victim"
        ]
    );
}

#[test]
fn tests_at_the_same_time_are_first_run_one_by_one() {
    let project = project();
    let found = project.find(&["cargo", "test", "--offline", "--lib", "_"]);
    assert_eq!(
        found.lines(),
        ["some_suite tests::d_victim failed: caused, some_suite tests::b_pollutes"]
    );
    assert_eq!(found.command()[..4], ["cargo", "test", "--offline", "-p"]);
}

#[test]
fn cargo_explains_a_crash_and_refuses_a_shuffle() {
    let mut project = project();
    project.set("CRASH", "1");
    let found = project.find(&[
        "--test",
        "f_crashes",
        "cargo",
        "test",
        "--lib",
        "--",
        "--test-threads=1",
    ]);
    assert_eq!(
        found.lines(),
        ["some_suite tests::f_crashes crashed: caused, some_suite tests::b_pollutes"]
    );
    let run = project.run(&["find", "--shuffle", "2", "cargo", "test"]);
    assert_eq!(run.code, Some(2));
    assert_eq!(
        run.stderr,
        "testsuspect: cargo test cannot run its tests in another order\n"
    );
}

#[test]
fn a_project_that_does_not_build_is_an_error() {
    let project = project();
    project.write("tests/whole.rs", "fn");
    let run = project.run(&["find", "cargo", "test"]);
    assert_eq!(run.code, Some(3));
    assert!(run.stderr.contains("tests/whole.rs:1"), "{}", run.stderr);
}

#[test]
fn a_failure_outside_of_the_tests_that_are_read_is_an_error() {
    let project = Project::new(&[
        ("Cargo.toml", MANIFEST),
        (
            "src/lib.rs",
            "/// ```\n/// assert!(false);\n/// ```\npub fn a() {}\n#[test]\nfn b() {}\n",
        ),
    ]);
    let run = project.run(&["find", "cargo", "test"]);
    assert_eq!((run.code, run.stdout.as_str()), (Some(3), ""));
    assert!(
        run.stderr
            .contains("exit code 101, but none of its 1 test did"),
        "{run:?}"
    );
}
