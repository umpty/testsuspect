use super::*;
use crate::hunt::Cause;

const NOTHING: Count = Count { shown: 0, runs: 0 };

fn count(shown: u32, runs: u32) -> Count {
    Count { shown, runs }
}

fn finding(outcome: Outcome, verdict: Verdict) -> Finding {
    Finding {
        test: "a.py::test_a".into(),
        outcome,
        message: None,
        verdict,
        causes: Vec::new(),
        files: Vec::new(),
        tied: Vec::new(),
        strays: Vec::new(),
        left_out: Vec::new(),
        command: None,
        tried: NOTHING,
        runs: 9,
    }
}

fn shown(finding: &Finding) -> String {
    let setting = Setting {
        is_parallel: true,
        has_reset: true,
    };
    shown_in(finding, setting)
}

fn shown_in(finding: &Finding, setting: Setting) -> String {
    let mut out = Vec::new();
    text(&mut out, finding, setting).unwrap();
    String::from_utf8(out).unwrap()
}

fn caused(tests: Vec<usize>, whole: Vec<usize>) -> Verdict {
    Verdict::Caused(Cause {
        tests,
        whole,
        tied: Vec::new(),
        with: count(9, 15),
        without: count(0, 14),
    })
}

#[test]
fn tells_every_verdict() {
    for (outcome, verdict, expected) in [
        (
            Outcome::Failed,
            Verdict::Random {
                alone: count(6, 10),
                after: count(1, 1),
            },
            "a.py::test_a fails at random, also alone\n\n  \
             alone      failed in 6 of 10 runs\n  after all  failed in 1 of 1 run\n",
        ),
        (
            Outcome::Hung,
            Verdict::Always(count(3, 3)),
            "a.py::test_a hangs by itself, not because of another test\n\n  \
             alone      hung in 3 of 3 runs\n",
        ),
        (
            Outcome::Passed,
            Verdict::Always(count(3, 3)),
            "a.py::test_a passes in the suite and alone\n\n  \
             alone      passed in 3 of 3 runs\n",
        ),
        (
            Outcome::Failed,
            Verdict::Remains {
                before: count(0, 2),
                after: count(7, 7),
            },
            "a.py::test_a fails because of something that stays behind between runs\n\n  \
             at first   alone failed in 0 of 2 runs\n  later      alone failed in 7 of 7 runs\n\n\
             Give --reset a command that puts back files, databases and the like.\n",
        ),
        (
            Outcome::Failed,
            Verdict::Unseen {
                alone: count(0, 2),
                after: count(0, 8),
            },
            "a.py::test_a failed in the suite and not again\n\n  \
             alone      failed in 0 of 2 runs\n  after all  failed in 0 of 8 runs\n\n\
             The suite ran tests at the same time, and here they run one after the other.\n",
        ),
        (
            Outcome::Crashed,
            Verdict::Unsure {
                smallest: Some(vec![1, 2, 3]),
                alone: count(1, 20),
                after: count(3, 9),
            },
            "a.py::test_a crashed in the suite, and the cause is not certain\n\n  \
             alone      crashed in 1 of 20 runs\n  after all  crashed in 3 of 9 runs\n  \
             fewest     crashed after 3 tests\n\nMore runs may tell: raise --max-runs.\n",
        ),
    ] {
        assert_eq!(shown(&finding(outcome, verdict)), expected);
    }
}

#[test]
fn tells_what_causes_it() {
    let mut one = finding(Outcome::Passed, caused(vec![4], vec![4]));
    one.causes = vec!["b.py::test_b".into()];
    one.files = vec!["b.py".into()];
    assert!(shown(&one).starts_with("a.py::test_a passes only after any test of b.py\n\n"));

    let mut many = finding(Outcome::Failed, caused((0..22).collect(), Vec::new()));
    many.causes = (0..22).map(|number| format!("t{number}")).collect();
    many.strays = vec!["same\u{7}".into()];
    many.tied = vec!["t3".into()];
    many.left_out = vec!["x".into(), "y".into()];
    many.tried = count(0, 2);
    many.message =
        Some("\n  no\tway\nat z.js:1\nnote: run with `RUST_BACKTRACE=1`\ntwo\nthree\nfour".into());
    let text = shown(&many);
    assert!(text.starts_with("a.py::test_a fails after these 22 tests together\n\n  t0\n  t1\n"));
    assert!(text.contains("  t19\n  and 2 more\n\n  with       failed in 9 of 15 runs\n"));
    assert!(text.contains("  error      no way\n             two\n             three\n\n"));
    assert!(text.contains("ran without being asked for: same\\u{7}\n"));
    assert!(text.contains("runs these with the others, needed or not: t3\n"));
    assert!(text.contains("they end the run when others are missing: x, y\n"));
    assert!(text.ends_with("\nRun by hand with the same tests, the runner does not show it.\n"));
}

#[test]
fn writes_one_document_for_programs() {
    let mut one = finding(Outcome::Failed, caused(vec![4], Vec::new()));
    one.causes = vec!["b".into()];
    one.command = Some(vec!["pytest".into(), "b".into(), "a".into()]);
    let unsure = Verdict::Unsure {
        smallest: None,
        alone: NOTHING,
        after: NOTHING,
    };
    let remains = Verdict::Remains {
        before: count(0, 2),
        after: count(7, 7),
    };
    let unseen = Verdict::Unseen {
        alone: count(0, 2),
        after: count(0, 8),
    };
    let findings = vec![
        one,
        finding(Outcome::Hung, unsure),
        finding(Outcome::Failed, remains),
        finding(Outcome::Failed, unseen),
    ];
    let inspection = Inspection {
        tests: 5,
        runs: 36,
        findings,
        setting: Setting::default(),
        seed: Some(3),
    };
    let mut out = Vec::new();
    json(&mut out, &inspection, "pytest").unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(out.lines().count(), 1);
    let document: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        (&document["seed"], &document["reset"]),
        (&json!(3), &json!(false))
    );
    assert_eq!(
        document["findings"][0],
        json!({
            "test": "a.py::test_a", "outcome": "failed", "message": null, "verdict": "caused",
            "causes": ["b"], "files": [], "tied": [], "strays": [], "left_out": [],
            "with": {"runs": 15, "shown": 9}, "without": {"runs": 14, "shown": 0},
            "alone": null, "after_all": null, "command": ["pytest", "b", "a"], "runs": 9,
        })
    );
    let verdicts = |place: usize| document["findings"][place]["verdict"].clone();
    assert_eq!(
        [verdicts(1), verdicts(2), verdicts(3)],
        ["unsure", "remains", "unseen"]
    );
}

#[test]
fn shows_control_characters_and_drops_colours() {
    assert_eq!(printable("a\u{1b}[1;31mb\u{1b}[0m"), "ab");
    assert_eq!(
        printable("\u{1b}[2Ja\u{1b}]0;x\u{7}"),
        "\\u{1b}[2Ja\\u{1b}]0;x\\u{7}"
    );
    assert_eq!(printable("\u{1b}[3"), "\\u{1b}[3");
    assert_eq!(printable("\u{e9}"), "\u{e9}");
}

#[test]
fn without_a_reset_something_left_behind_is_never_ruled_out() {
    let failed = finding(Outcome::Failed, Verdict::Always(count(3, 3)));
    assert_eq!(
        shown_in(&failed, Setting::default()),
        "a.py::test_a fails alone too\n\n  alone      failed in 3 of 3 runs\n\n\
         Either it needs no other test for that, or an earlier run left something behind, such as\n\
         a file or a row in a database. To know, give --reset a command that puts it back.\n"
    );
}
