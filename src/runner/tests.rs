use std::fs;

use proptest::prelude::*;
use tempfile::TempDir;

use super::*;
use crate::suite::Outcome;

/// Reads a report and an output as a runner does after a run. A test without an end
/// counts as crashed.
fn read(runner: &dyn Runner, report: &str, output: &str) -> Log {
    let directory = TempDir::new().unwrap();
    let workspace = Workspace::new(directory.path(), runner.joins_output());
    fs::write(&workspace.files.report, report).unwrap();
    fs::write(&workspace.files.stderr, "").unwrap();
    fs::write(&workspace.files.stdout, output).unwrap();
    let mut log = runner.read(&workspace).unwrap();
    log.settle(Some(Outcome::Crashed));
    log
}

fn runner(command: &str) -> Box<dyn Runner> {
    let words: Vec<String> = command.split(' ').map(ToOwned::to_owned).collect();
    let (kind, last) = Kind::detect(&words).unwrap();
    kind.runner(&words, last)
}

fn lines(log: &Log) -> Vec<String> {
    let entries = log.entries.iter();
    entries
        .map(|entry| format!("{}: {:?}", entry.test, entry.outcome.unwrap()))
        .collect()
}

#[test]
fn finds_the_runner_in_a_command() {
    let detect = |command: &str| {
        let words: Vec<String> = command.split(' ').map(ToOwned::to_owned).collect();
        Kind::detect(&words)
    };
    for (command, kind, last) in [
        ("pytest", Kind::Pytest, 0),
        ("uv run python -m pytest -x", Kind::Pytest, 4),
        ("py.test", Kind::Pytest, 0),
        ("node ./node_modules/jest/bin/jest.js", Kind::Jest, 1),
        ("npx vitest run", Kind::Vitest, 1),
        ("php phpunit.phar", Kind::Phpunit, 1),
        ("vendor/bin/pest", Kind::Pest, 0),
        ("bundle exec rspec", Kind::Rspec, 2),
        ("go test ./...", Kind::Go, 1),
        ("cargo +nightly test", Kind::Cargo, 2),
        ("cargo t", Kind::Cargo, 1),
        ("cargo nextest run", Kind::Nextest, 2),
        ("./mvnw -B test", Kind::Maven, 0),
    ] {
        assert_eq!(detect(command), Some((kind, last)), "{command}");
    }
    for command in [
        "npm test",
        "go build",
        "cargo build",
        "cargo",
        "cargo nextest list",
        "py",
    ] {
        assert_eq!(detect(command), None, "{command}");
    }
}

const TEAMCITY: &str = r#"
##teamcity[testCount count='5' flowId='1']
##teamcity[testStarted name='testOne' locationHint='php_qn:///s/ATest.php::\App\ATest::testOne' flowId='1']
##teamcity[testFinished name='testOne' duration='0' flowId='1']
##teamcity[testStarted name='testD with data set "it|'s||"' locationHint='php_qn:///s/ATest.php::\App\ATest::testD with data set "it|'s||"' flowId='1']
##teamcity[testFailed name='testD with data set "it|'s||"' message='x is |'y|'|n|0x00e9|[no|]' details='' flowId='1']
##teamcity[testFinished name='testD with data set "it|'s||"' duration='0' flowId='1']
##teamcity[testStarted name='testSkip' locationHint='php_qn:///s/ATest.php::\App\ATest::testSkip' flowId='1']
##teamcity[testIgnored name='testSkip' message='no' details='' duration='0' flowId='1']
##teamcity[testFinished name='testSkip' duration='0' flowId='1']
##teamcity[testStarted name='testEnds' locationHint='php_qn:///s/BTest.php::\App\BTest::testEnds' flowId='1']
"#;

#[test]
fn reads_and_filters_phpunit() {
    let mut phpunit = runner("vendor/bin/phpunit --filter x --stop-on-failure --order-by random");
    let log = read(&*phpunit, TEAMCITY, "Runtime: PHP 8\nRandom Seed:   77\n");
    assert_eq!(
        lines(&log),
        [
            "App\\ATest::testOne: Passed",
            "App\\ATest::testD with data set \"it's|\": Failed",
            "App\\BTest::testEnds: Crashed"
        ]
    );
    assert_eq!(
        log.entries[1].message.as_deref(),
        Some("x is 'y'\n\u{e9}[no]")
    );
    phpunit.learn(&log);
    let suite = Suite::new(&log);
    let tests = [&suite.tests[1], &suite.tests[2]];
    assert_eq!(
        phpunit.plain(&suite, &tests).unwrap(),
        [
            "vendor/bin/phpunit",
            "--filter",
            r#"/^(App\\ATest::testD with data set "it's\|"|App\\BTest::.*)$/s"#,
            "--order-by=random",
            "--random-order-seed=77"
        ]
    );
}

#[test]
fn filters_pest_by_the_description_behind_a_method() {
    let pest = runner("vendor/bin/pest --parallel");
    let report = "##teamcity[testStarted name='x' \
                  locationHint='php_qn:///s/T.php(1) : eval()|'d code::\\P\\Tests\\ATest::\
                  __pest_evaluable_it_does_a__b with data set \"(2)\"' flowId='1']\n\
                  ##teamcity[testFinished name='x' duration='1']\n\
                  ##teamcity[testStarted name='y' locationHint='php_qn:///s/Z.php::\\ZTest::testZ']\n\
                  ##teamcity[testFinished name='y' duration='1']\n\
                  ##teamcity[testStarted name='z' locationHint='php_qn:///s/Z.php::\\ZTest::testY']\n\
                  ##teamcity[testFinished name='z' duration='1']\n";
    let log = read(&*pest, report, "");
    assert_eq!(
        lines(&log),
        [
            "Tests\\ATest::it does a  b with data set \"(2)\": Passed",
            "ZTest::testZ: Passed",
            "ZTest::testY: Passed"
        ]
    );
    let suite = Suite::new(&log);
    let filter = |tests: &[&Test]| pest.plain(&suite, tests).unwrap()[2].clone();
    assert_eq!(filter(&[&suite.tests[0]]), r"/^Tests\\ATest::.*$/s");
    assert_eq!(filter(&[&suite.tests[1]]), r"/^ZTest::testZ$/s");
    let mut two = suite.clone();
    let mut other = two.tests[0].clone();
    other.name = "__pest_evaluable_other".into();
    two.tests.push(other);
    assert_eq!(
        pest.plain(&two, &[&two.tests[0]]).unwrap()[2],
        r#"/^Tests\\ATest::it.does.a.{1,2}b with data set "\(2\)"$/s"#
    );
}

#[test]
fn a_long_choice_is_written_as_what_it_leaves_out() {
    let phpunit = runner("phpunit");
    let tests: Vec<Test> = (0..2000)
        .map(|number| {
            phpunit.parse(&format!(
                "Some\\Long\\Name\\Space{}::test{number}",
                number / 4
            ))
        })
        .collect();
    let suite = Suite { tests };
    let chosen: Vec<&Test> = suite.tests.iter().skip(5).collect();
    let words = phpunit.plain(&suite, &chosen).unwrap();
    assert_eq!(
        words[2],
        r"/^(?!(Some\\Long\\Name\\Space1::test4|Some\\Long\\Name\\Space0::.*)$)/s"
    );
}

#[test]
fn a_failure_stays_when_the_same_name_ends_again() {
    let report = r#"{"event":"start","file":"a","name":"x"}
{"event":"result","file":"a","name":"x","result":"failed","message":"no"}
{"event":"start","file":"a","name":"x"}
{"event":"result","file":"a","name":"x","result":"passed","message":null}
{"event":"start","file":"a","name":"y"}
{"event":"result","file":"a","name":"y","result":"skipped"}
{"event":"start","file":"a","name":"z"}
{"event":"resu"#;
    let log = read(&*runner("jest"), report, "");
    assert_eq!(lines(&log), ["a > x: Failed", "a > z: Crashed"]);
}

const PIECES: [&str; 11] = [
    "##teamcity[testStarted locationHint='php_qn:///a::\\A::b'",
    "##teamcity[testFailed message='|0x",
    "]",
    "test a ... ",
    "---- a stdout ----",
    "     Running unittests src/lib.rs (target/a-1)",
    r#"{"Action":"run","Test":"A"}"#,
    r#"{"type":"test","event":"started","name":"a::b$c"}"#,
    r#"{"event":"result","file":"","name":"","result":""}"#,
    "ok",
    "\n",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]
    /// Nothing that a test prints may end this program.
    #[test]
    fn any_output_can_be_read(
        parts in prop::collection::vec((0..PIECES.len(), "\\PC{0,8}"), 0..12)
    ) {
        let parts = parts.iter().map(|(piece, noise)| format!("{}{noise}", PIECES[*piece]));
        let text: String = parts.collect();
        for command in [
            "pytest", "vitest", "rspec", "phpunit", "pest", "go test", "cargo test",
            "cargo nextest run",
        ] {
            read(&*runner(command), &text, &text);
        }
    }
}

#[test]
fn patterns_escape_every_sign() {
    assert_eq!(
        pattern::escape(r"a.b|c$^\/[x](y){z}*+?"),
        r"a\.b\|c\$\^\\\/\[x\]\(y\)\{z\}\*\+\?"
    );
    assert_eq!(pattern::any_of(&["a".into()]), "^a$");
    assert_eq!(pattern::any_of(&["a".into(), "b".into()]), "^(a|b)$");
}

const GO: &str = r#"{"ImportPath":"x.com/g","Action":"build-output","Output":"note\n"}
{"Action":"output","Package":"x.com/g","Output":"-test.shuffle 7\n"}
{"Action":"run","Package":"x.com/g","Test":"TestLate"}
{"Action":"pause","Package":"x.com/g","Test":"TestLate"}
{"Action":"run","Package":"x.com/g","Test":"TestB"}
{"Action":"run","Package":"x.com/g","Test":"TestB/part"}
{"Action":"output","Package":"x.com/g","Test":"TestB/part","Output":"=== RUN   TestB/part\n"}
{"Action":"output","Package":"x.com/g","Test":"TestB/part","Output":"    b_test.go:8: dirty\n"}
{"Action":"fail","Package":"x.com/g","Test":"TestB/part"}
{"Action":"fail","Package":"x.com/g","Test":"TestB"}
{"Action":"run","Package":"x.com/g","Test":"TestSkip"}
{"Action":"skip","Package":"x.com/g","Test":"TestSkip"}
not json
{"Action":"cont","Package":"x.com/g","Test":"TestLate"}
{"Action":"pass","Package":"x.com/g","Test":"TestLate"}
{"Action":"run","Package":"x.com/other","Test":"TestEnds"}
"#;

#[test]
fn reads_go_and_repeats_its_order() {
    let mut go = runner("go test -v -run Test -timeout 60s -race ./... -args -x");
    let log = read(&*go, "", GO);
    assert_eq!(
        lines(&log),
        [
            "x.com/g TestB: Failed",
            "x.com/g TestLate: Passed",
            "x.com/other TestEnds: Crashed"
        ]
    );
    assert_eq!(
        log.entries[0].message.as_deref(),
        Some("b_test.go:8: dirty")
    );
    assert_eq!(log.problems, ["note\n"]);
    assert!(
        go.readable(GO.into())
            .starts_with("note\n-test.shuffle 7\n")
    );
    let named = go.parse("x.com/g TestB");
    assert_eq!(named, log.entries[0].test);
    assert!(!go.reaches(&log.entries[0].test, &log.entries[2].test));

    let directory = TempDir::new().unwrap();
    let workspace = Workspace::new(directory.path(), false);
    let whole = go.whole(&workspace, Some(3)).words.join(" ");
    assert_eq!(
        whole,
        "go test -run=Test -timeout=60s -race -json -shuffle=3 -count=1 ./... -args -x"
    );
    go.learn(&log);
    let suite = Suite::new(&log);
    let tests = [&suite.tests[0], &suite.tests[1]];
    let end = "-count=1 -shuffle=7 -run=^(TestB|TestLate)$ x.com/g -args -x";
    assert_eq!(
        go.plain(&suite, &tests).unwrap().join(" "),
        format!("go test -timeout=60s -race {end}")
    );
    assert_eq!(
        go.only(&workspace, &suite, &tests).words.join(" "),
        format!("go test -timeout=60s -race -json -parallel=1 {end}")
    );
}
