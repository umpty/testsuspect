use crate::common::{Project, installed};

const SOURCE: &str = "\
#[test]
fn a() {}
#[test]
fn b_writes() { std::fs::write(\"left\", \"\").unwrap() }
#[test]
fn c_victim() { assert!(!std::path::Path::new(\"left\").exists()) }
#[test]
#[ignore]
fn d() {}
";

#[test]
fn nextest_shows_a_polluter_outside_of_the_process() {
    let Some(place) = installed("nextest") else {
        return;
    };
    let mut project = Project::new(&[
        (
            "Cargo.toml",
            "[package]\nname = \"suite\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/lib.rs", "#[test]\nfn unit() {}\n"),
        ("src/main.rs", "fn main() {}\n#[test]\nfn unit() {}\n"),
        ("tests/whole.rs", SOURCE),
    ]);
    project.set(
        "PATH",
        format!("{}:{}", place.display(), std::env::var("PATH").unwrap()),
    );
    let find = |threads: &str| {
        project.find(&[
            "--reset",
            "rm -f left",
            "cargo",
            "nextest",
            "run",
            "-j",
            threads,
        ])
    };
    let found = find("1");
    assert_eq!(
        found.lines(),
        ["suite::whole c_victim failed: caused, suite::whole b_writes"]
    );
    assert_eq!(found.document["tests"], 5);
    assert_eq!(
        found.command(),
        [
            "cargo",
            "nextest",
            "run",
            "--no-fail-fast",
            "--test-threads=1",
            "--retries=0",
            "-E",
            "binary_id(=suite::whole) & test(=b_writes) | binary_id(=suite::whole) & test(=c_victim)"
        ]
    );
    std::fs::remove_file(project.path("left")).ok();
    let run = project.run(&["find", "cargo", "nextest", "run", "-j1"]);
    assert!(
        run.stdout.contains("an earlier run left something behind"),
        "{run:?}"
    );
    let run = project.run(&["find", "cargo", "nextest", "run", "--features", "nonsense"]);
    assert_eq!(run.code, Some(3));
    assert!(run.stderr.contains("nonsense"), "{}", run.stderr);
}
