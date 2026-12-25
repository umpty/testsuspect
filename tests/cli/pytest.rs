use std::process::Command;

use crate::common::{Project, installed, numbered};

const STATE: (&str, &str) = ("state.py", "dirty = set()\n");

/// A suite that runs with the installed pytest, which takes the place of `pytest`.
fn project(files: &[(&str, &str)]) -> Option<Project> {
    let programs = installed("python")?.join("bin");
    let mut project = Project::new(files);
    let path = std::env::var("PATH").unwrap();
    project.set("PATH", format!("{}:{path}", programs.display()));
    project.set("PYTEST_ADDOPTS", "-p no:randomly");
    project.write("state.py", STATE.1);
    Some(project)
}

fn many(count: usize) -> String {
    numbered(
        count,
        "def test_#(): pass
",
    )
}

#[test]
fn finds_one_polluter_and_a_command_that_shows_it() {
    let Some(project) = project(&[
        ("test_a.py", &many(20)),
        (
            "test_b.py",
            &("import state\ndef test_pollutes(): state.dirty.add('b')\n".to_owned() + &many(9)),
        ),
        ("test_c.py", &many(20)),
        (
            "test_z.py",
            "import state\ndef test_victim(): assert not state.dirty\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["pytest"]);
    assert_eq!(
        found.lines(),
        ["test_z.py::test_victim failed: caused, test_b.py::test_pollutes"]
    );
    assert_eq!(found.run.code, Some(1));
    let command = found.command();
    assert_eq!(
        command,
        [
            "pytest",
            "test_b.py::test_pollutes",
            "test_z.py::test_victim"
        ]
    );
    let run = found.finding()["runs"].as_u64().unwrap();
    assert!(run <= 20, "{run} runs");
}

#[test]
fn a_suite_that_turns_warnings_into_errors_is_explained() {
    for version in ["9.0", "9.1", "9.2"] {
        let Some(mut project) = project(&[
            ("pytest.ini", "[pytest]\nfilterwarnings = error\n"),
            (
                "test_a.py",
                "import pytest, state\nassert pytest.__version__.startswith(state.version)\n\
                 def test_a(): state.dirty.add(1)\ndef test_n(): pass\n",
            ),
            (
                "test_z.py",
                "import state\ndef test_z(): assert not state.dirty\n",
            ),
        ]) else {
            return;
        };
        project.write(
            "state.py",
            &format!("dirty = set()\nversion = '{version}.'\n"),
        );
        // The installed pytest is the last of these.
        let older = installed("python")
            .unwrap()
            .join(format!("pytest-{version}"));
        project.set("PYTHONPATH", older.display().to_string());
        project.set("PYTEST_ADDOPTS", "");
        project.set("PYTEST_DISABLE_PLUGIN_AUTOLOAD", "1");
        let found = project.find(&["python", "-m", "pytest"]);
        assert_eq!(
            found.lines(),
            ["test_z.py::test_z failed: caused, test_a.py::test_a"],
            "{version}"
        );
        assert!(!found.run.stderr.contains("Warning"), "{:?}", found.run);
    }
}

#[test]
fn finds_two_polluters_that_only_work_together() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add('a')\ndef test_n(): pass\n",
        ),
        ("test_b.py", &many(10)),
        (
            "test_c.py",
            "import state\ndef test_c(): state.dirty.add('c')\ndef test_n(): pass\n",
        ),
        (
            "test_z.py",
            "import state\ndef test_victim(): assert len(state.dirty) < 2\n",
        ),
    ]) else {
        return;
    };
    assert_eq!(
        project.find(&["pytest"]).lines(),
        ["test_z.py::test_victim failed: caused, test_a.py::test_a, test_c.py::test_c"]
    );
}

#[test]
fn a_cleaner_in_between_is_not_blamed() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add('a')\n",
        ),
        (
            "test_b.py",
            "import state\ndef test_b(): state.dirty.clear()\n",
        ),
        (
            "test_c.py",
            "import state\ndef test_c(): state.dirty.add('c')\ndef test_n(): pass\n",
        ),
        (
            "test_z.py",
            "import state\ndef test_victim(): assert not state.dirty\n",
        ),
    ]) else {
        return;
    };
    assert_eq!(
        project.find(&["pytest"]).lines(),
        ["test_z.py::test_victim failed: caused, test_c.py::test_c"]
    );
}

#[test]
fn finds_what_a_test_needs_to_pass() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add('a')\n",
        ),
        ("test_b.py", &many(5)),
        (
            "test_z.py",
            "import state\ndef test_needs(): assert state.dirty\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["--test", "needs", "pytest"]);
    assert_eq!(
        found.lines(),
        ["test_z.py::test_needs passed: caused, test_a.py::test_a"]
    );
    assert_eq!(found.run.code, Some(1));
}

#[test]
fn a_file_that_pollutes_when_it_loads_is_named_as_a_file() {
    let Some(project) = project(&[
        ("test_a.py", &many(5)),
        (
            "test_b.py",
            &("import state\nstate.dirty.add('b')\n".to_owned() + &many(6)),
        ),
        (
            "test_z.py",
            "import state\ndef test_victim(): assert not state.dirty\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["pytest"]);
    assert_eq!(found.finding()["files"][0], "test_b.py");
}

#[test]
fn a_random_test_blames_nobody() {
    let Some(project) = project(&[
        ("test_a.py", &many(30)),
        (
            "test_z.py",
            "import os, random\ndef test_victim():\n    assert not os.path.exists('first') or \
             int(open('count').read()) % 2\n",
        ),
        (
            "conftest.py",
            "import os\ncount = int(open('count').read()) + 1 if os.path.exists('count') else 0\n\
             open('count', 'w').write(str(count))\n",
        ),
        ("first", ""),
    ]) else {
        return;
    };
    let found = project.find(&["pytest"]);
    assert_eq!(found.lines(), ["test_z.py::test_victim failed: random"]);
    assert_eq!(found.run.code, Some(1));
}

#[test]
fn a_test_that_fails_by_itself_is_told_apart() {
    let Some(project) = project(&[
        ("test_a.py", &many(3)),
        (
            "test_z.py",
            "def test_broken(): assert 1 == 2, 'one is not two'\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["pytest"]);
    assert_eq!(found.lines(), ["test_z.py::test_broken failed: always"]);
    assert_eq!(found.document["runs"], 5);
    let text = project.run(&["find", "--quiet", "--reset", "true", "pytest"]);
    assert_eq!(
        text.stdout,
        "test_z.py::test_broken fails by itself, not because of another test\n\n  \
         alone      failed in 3 of 3 runs\n  \
         error      AssertionError: one is not two\n             assert 1 == 2\n  \
         show it    pytest test_z.py::test_broken\n"
    );
    assert_eq!(text.stderr, "");
}

#[test]
fn something_that_stays_on_disk_is_not_taken_for_an_order() {
    let files = [
        (
            "test_a.py",
            "def test_writes(): open('left', 'w').close()\ndef test_n(): pass\n",
        ),
        (
            "test_b.py",
            "import os\ndef test_victim(): assert not os.path.exists('left')\n",
        ),
    ];
    let Some(project) = project(&files) else {
        return;
    };
    let found = project.find(&["--reset", "rm -f left", "pytest"]);
    assert_eq!(
        found.lines(),
        ["test_b.py::test_victim failed: caused, test_a.py::test_writes"]
    );
    // The first two runs alone pass, and then the search leaves the file behind.
    project.write(
        "reset",
        "test $(wc -l < runs) -gt 3 || rm -f left; echo >> runs\n",
    );
    project.write("runs", "");
    let found = project.find(&["--reset", "sh reset", "pytest"]);
    assert_eq!(found.lines(), ["test_b.py::test_victim failed: remains"]);
}

#[test]
fn explains_a_hang_and_a_crash() {
    let Some(project) = project(&[
        (
            "test_a.py",
            &("import state\ndef test_a(): state.dirty.add('a')\n".to_owned() + &many(3)),
        ),
        (
            "test_b.py",
            "import state, time\ndef test_hangs():\n    if state.dirty: time.sleep(600)\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["--timeout", "8", "pytest"]);
    assert_eq!(
        found.lines(),
        ["test_b.py::test_hangs hung: caused, test_a.py::test_a"]
    );

    project.write(
        "test_b.py",
        "import state, os\ndef test_crashes():\n    if state.dirty: os.kill(os.getpid(), 9)\n",
    );
    let found = project.find(&["pytest"]);
    assert_eq!(
        found.lines(),
        ["test_b.py::test_crashes crashed: caused, test_a.py::test_a"]
    );
}

#[test]
fn a_test_that_crashes_without_the_others_does_not_stop_the_search() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add('a')\n",
        ),
        (
            "test_b.py",
            "import state, os\ndef test_b():\n    if 'a' not in state.dirty: os.kill(os.getpid(), 9)\n",
        ),
        (
            "test_c.py",
            "import state\ndef test_c(): state.dirty.add('c')\n",
        ),
        ("test_d.py", &many(3)),
        (
            "test_z.py",
            "import state\ndef test_victim(): assert 'c' not in state.dirty\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["pytest"]);
    assert_eq!(
        found.lines(),
        ["test_z.py::test_victim failed: caused, test_c.py::test_c"]
    );
    assert_eq!(found.finding()["left_out"][0], "test_b.py::test_b");
}

#[test]
fn follows_the_order_and_the_seed_of_a_plugin() {
    let Some(mut project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_victim(): assert not state.dirty\n",
        ),
        (
            "test_b.py",
            &("import state\ndef test_b(): state.dirty.add('b')\n".to_owned() + &many(4)),
        ),
    ]) else {
        return;
    };
    project.set("PYTEST_ADDOPTS", "");
    let seed = (1..50).find(|seed| {
        let seed = format!("--randomly-seed={seed}");
        project
            .run(&["find", "--max-runs", "10", "pytest", &seed])
            .code
            != Some(0)
    });
    let seed = format!("--randomly-seed={}", seed.unwrap());
    let found = project.find(&["pytest", &seed, "."]);
    assert_eq!(
        found.lines(),
        ["test_a.py::test_victim failed: caused, test_b.py::test_b"]
    );
    let command = found.command();
    assert!(
        command.contains(&"--randomly-dont-reorganize".to_owned()),
        "{command:?}"
    );
    assert!(!command.contains(&".".to_owned()), "{command:?}");
}

#[test]
fn reads_the_order_of_every_worker() {
    let Some(project) = project(&[
        (
            "test_a.py",
            &("import state\ndef test_a(): state.dirty.add('a')\n".to_owned() + &many(4)),
        ),
        (
            "test_b.py",
            "import state\ndef test_victim(): assert not state.dirty\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["pytest", "-n1", "--cov"]);
    assert_eq!(
        found.lines(),
        ["test_b.py::test_victim failed: caused, test_a.py::test_a"]
    );
    assert_eq!(found.command()[1..4], ["-n1", "--cov", "-n0"]);
}

#[test]
fn a_random_order_is_tried_when_nothing_fails() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_victim(): assert not state.dirty\n",
        ),
        (
            "test_b.py",
            &("import state\ndef test_b(): state.dirty.add('b')\n".to_owned() + &many(4)),
        ),
    ]) else {
        return;
    };
    let nothing = project.run(&["find", "pytest"]);
    assert_eq!(nothing.code, Some(0));
    assert_eq!(
        nothing.stderr,
        "testsuspect: no test fails: 6 tests, 1 run\n"
    );
    let found = project.find(&["--shuffle", "30", "pytest"]);
    assert_eq!(
        found.lines(),
        ["test_a.py::test_victim failed: caused, test_b.py::test_b"]
    );
    assert!(found.document["seed"].as_u64().unwrap() >= 1);
}

#[test]
fn a_suite_that_does_not_load_is_an_error() {
    let Some(project) = project(&[("test_a.py", "def test_a(: pass\n")]) else {
        return;
    };
    let run = project.run(&["find", "pytest"]);
    assert_eq!((run.code, run.stdout.as_str()), (Some(3), ""));
    assert!(
        run.stderr.contains("cannot load test_a.py"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_name_has_to_fit_one_test() {
    let Some(project) = project(&[("test_a.py", &many(13))]) else {
        return;
    };
    let run = project.run(&["find", "--quiet", "--test", "test_1", "pytest"]);
    assert_eq!(run.code, Some(3));
    assert_eq!(
        run.stderr,
        "testsuspect: test_1 is in the name of several tests: test_a.py::test_1, \
         test_a.py::test_10 and 2 more\n"
    );
    let run = project.run(&["find", "--quiet", "--test", "nothing", "pytest"]);
    assert_eq!(run.code, Some(3));
    assert!(
        run.stderr
            .contains("no test that ran has nothing in its name")
    );
    let run = project.run(&["find", "--quiet", "--test", "test_a.py::test_1", "pytest"]);
    assert_eq!(run.code, Some(0));
    assert!(run.stdout.contains("passes in the suite and alone"));
}

#[test]
fn runs_chosen_tests_in_the_given_order() {
    let Some(project) = project(&[("test_a.py", &many(3))]) else {
        return;
    };
    let run = project.run(&[
        "run",
        "--test",
        "test_a.py::test_2",
        "--test",
        "test_a.py::test_0",
        "pytest",
        "-v",
    ]);
    assert_eq!(run.code, Some(0), "{run:?}");
    let place = |name: &str| run.stdout.find(name).unwrap();
    assert!(place("test_2") < place("test_0"));
    assert!(!run.stdout.contains("test_1"));
}

#[test]
fn the_tests_of_the_user_are_left_as_they_were() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add('a')\n",
        ),
        (
            "test_z.py",
            "import state\ndef test_victim(): assert not state.dirty\n",
        ),
    ]) else {
        return;
    };
    let list = || {
        let mut command = Command::new("find");
        command
            .arg(project.path(""))
            .args(["-not", "-path", "*__pycache__*"]);
        String::from_utf8(command.output().unwrap().stdout).unwrap()
    };
    project.find(&["pytest", "-p", "no:cacheprovider"]);
    let before = list();
    assert!(!before.contains("testsuspect"), "{before}");
}

#[test]
fn a_test_that_only_passes_in_the_usual_order_gets_the_test_it_needs() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add('a')\n",
        ),
        ("test_b.py", &many(3)),
        (
            "test_z.py",
            "import state\ndef test_needs(): assert state.dirty\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["--shuffle", "30", "pytest"]);
    assert_eq!(
        found.lines(),
        ["test_z.py::test_needs passed: caused, test_a.py::test_a"]
    );
}

#[test]
fn a_named_test_is_also_tried_after_later_ones() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_first(): pass\ndef test_victim(): assert not state.dirty\ndef test_c(): pass\n",
        ),
        ("test_b.py", &many(5)),
        (
            "test_z.py",
            "import state\ndef test_z(): state.dirty.add('z')\ndef test_n(): pass\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["--test", "victim", "pytest"]);
    assert_eq!(
        found.lines(),
        ["test_a.py::test_victim failed: caused, test_z.py::test_z"]
    );
}

#[test]
fn a_test_on_another_worker_is_a_suspect_also_when_it_started_later() {
    let wait = "import os, time\ndef wait(path):\n    \
                while 'PYTEST_XDIST_WORKER' in os.environ and not os.path.exists(path):\n        \
                time.sleep(0.01)\n";
    let Some(project) = project(&[
        ("sync.py", wait),
        (
            "test_a.py",
            "import os, sync\ndef test_victim():\n    open('begun', 'w').close()\n    \
             sync.wait('left')\n    assert not os.path.exists('left')\n",
        ),
        (
            "test_b.py",
            "import sync\ndef test_writes():\n    sync.wait('begun')\n    open('left', 'w').close()\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["--reset", "rm -f left begun", "pytest", "-n2"]);
    assert_eq!(
        found.lines(),
        ["test_a.py::test_victim failed: caused, test_b.py::test_writes"]
    );
}

#[test]
fn a_file_left_behind_is_never_ruled_out_without_a_reset() {
    let files = [
        ("test_a.py", "def test_a(): open('left', 'w').close()\n"),
        (
            "test_z.py",
            "import os\ndef test_z(): assert not os.path.exists('left')\n",
        ),
    ];
    let Some(project) = project(&files) else {
        return;
    };
    let run = project.run(&["find", "pytest", "-q"]);
    assert!(
        run.stdout
            .starts_with("test_z.py::test_z fails alone too\n"),
        "{run:?}"
    );
    assert!(
        run.stdout.contains("an earlier run left something behind"),
        "{run:?}"
    );
    assert!(
        !run.stdout.contains("not because of another test"),
        "{run:?}"
    );
    std::fs::remove_file(project.path("left")).unwrap();
    let found = project.find(&["pytest", "-q"]);
    assert_eq!(found.document["reset"], false);
    let found = project.find(&["--reset", "rm -f left", "pytest", "-q"]);
    assert_eq!(found.document["reset"], true);
    assert_eq!(
        found.lines(),
        ["test_z.py::test_z failed: caused, test_a.py::test_a"]
    );
}

#[test]
fn the_command_fits_the_directory_it_is_given_in() {
    let Some(project) = project(&[
        ("pytest.ini", "[pytest]\n"),
        ("tests/state.py", "dirty = set()\n"),
        (
            "tests/test_a.py",
            "import state\ndef test_a(): state.dirty.add(1)\n",
        ),
        (
            "tests/test_z.py",
            "import state\ndef test_z(): assert not state.dirty\n",
        ),
    ]) else {
        return;
    };
    let mut command = project.command(&["find", "--json", "pytest"]);
    let output = command.current_dir(project.path("tests")).output().unwrap();
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let command = document["findings"][0]["command"].as_array().unwrap();
    let words: Vec<&str> = command.iter().map(|word| word.as_str().unwrap()).collect();
    assert_eq!(words[0], "pytest", "{words:?}");
    let path = std::env::split_paths(&project.variable("PATH"))
        .next()
        .unwrap();
    let output = Command::new(path.join("pytest"))
        .current_dir(project.path("tests"))
        .env("PYTEST_ADDOPTS", project.variable("PYTEST_ADDOPTS"))
        .args(&words[1..])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("1 failed, 1 passed"), "{words:?}: {text}");
}

#[test]
fn a_command_that_does_not_run_the_test_is_not_printed() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add(1)\n",
        ),
        (
            "test_z.py",
            "import state\ndef test_z(): assert not state.dirty\n",
        ),
        // Fails without running anything when tests are named on the command line.
        (
            "conftest.py",
            "import pytest\ndef pytest_configure(config):\n    \
             if any('::' in word for word in config.invocation_params.args):\n        \
             raise pytest.UsageError('no')\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["pytest"]);
    assert_eq!(
        found.lines(),
        ["test_z.py::test_z failed: caused, test_a.py::test_a"]
    );
    assert_eq!(found.command()[..2], ["testsuspect", "run"]);
}

#[test]
fn a_runner_that_fails_without_a_failed_test_is_an_error() {
    let Some(project) = project(&[
        ("test_a.py", &many(3)),
        (
            "conftest.py",
            "def pytest_sessionfinish(session): session.exitstatus = 1\n",
        ),
    ]) else {
        return;
    };
    let run = project.run(&["find", "pytest"]);
    assert_eq!((run.code, run.stdout.as_str()), (Some(3), ""));
    assert!(
        run.stderr
            .contains("the command failed with exit code 1, but none of its 3 tests did"),
        "{run:?}"
    );
}

#[test]
fn a_test_that_hangs_and_prints_is_stopped() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add(1)\ndef test_n(): pass\n",
        ),
        (
            "test_z.py",
            "import state, sys, time\ndef test_z():\n    while state.dirty:\n        \
             print('waiting', file=sys.__stdout__, flush=True)\n        time.sleep(0.1)\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["--timeout", "8", "pytest", "-s"]);
    assert_eq!(
        found.lines(),
        ["test_z.py::test_z hung: caused, test_a.py::test_a"]
    );
}

#[test]
fn a_report_of_the_suite_is_not_overwritten_by_a_part_of_it() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add(1)\n",
        ),
        ("test_b.py", &many(5)),
        (
            "test_z.py",
            "import state\ndef test_z(): assert not state.dirty\n",
        ),
        ("pytest.ini", "[pytest]\naddopts = --junitxml=other.xml\n"),
    ]) else {
        return;
    };
    let found = project.find(&["pytest", "--junitxml=report.xml"]);
    assert!(
        !found
            .command()
            .contains(&"--junitxml=report.xml".to_owned())
    );
    let report = std::fs::read_to_string(project.path("report.xml")).unwrap();
    assert!(report.contains("tests=\"7\""), "{report}");
    project.write("pytest.ini", "[pytest]\naddopts = --junitxml=other.xml\n");
    project.find(&["pytest"]);
    let report = std::fs::read_to_string(project.path("other.xml")).unwrap();
    assert!(report.contains("tests=\"7\""), "{report}");
}

#[test]
fn a_run_in_another_order_than_asked_for_is_an_error() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add(1)\ndef test_n(): pass\n",
        ),
        (
            "test_z.py",
            "import state\ndef test_z(): assert not state.dirty\n",
        ),
        (
            "conftest.py",
            "import os, pytest\n@pytest.hookimpl(hookwrapper=True)\n\
             def pytest_collection_modifyitems(items):\n    yield\n    \
             if 'TESTSUSPECT_TESTS' in os.environ: items.reverse()\n",
        ),
    ]) else {
        return;
    };
    let run = project.run(&["find", "pytest"]);
    assert_eq!((run.code, run.stdout.as_str()), (Some(3), ""));
    assert!(
        run.stderr.contains("the runner did not keep the order"),
        "{run:?}"
    );
}

#[test]
fn a_run_that_changes_the_order_once_is_done_again() {
    let Some(project) = project(&[
        (
            "test_a.py",
            "import state\ndef test_a(): state.dirty.add(1)\ndef test_n(): pass\n",
        ),
        (
            "test_z.py",
            "import state\ndef test_z(): assert not state.dirty\n",
        ),
        (
            "conftest.py",
            "import os, pytest\n@pytest.hookimpl(hookwrapper=True)\n\
             def pytest_collection_modifyitems(items):\n    yield\n    \
             if 'TESTSUSPECT_TESTS' in os.environ and len(items) > 1 and not os.path.exists('changed'):\n        \
             open('changed', 'w').close()\n        items.reverse()\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["pytest"]);
    assert!(project.path("changed").exists());
    assert_eq!(
        found.lines(),
        ["test_z.py::test_z failed: caused, test_a.py::test_a"]
    );
}

#[test]
fn an_uncertain_answer_names_no_test_and_keeps_to_the_limit() {
    let Some(project) = project(&[
        ("test_a.py", &many(60)),
        (
            "test_b.py",
            "import state\ndef test_b(): state.dirty.add(1)\n",
        ),
        (
            "test_z.py",
            "import state\ndef test_z(): assert not state.dirty\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["--max-runs", "10", "pytest"]);
    assert_eq!(found.lines(), ["test_z.py::test_z failed: unsure"]);
    assert!(found.finding()["runs"].as_u64().unwrap() <= 10);
    assert_eq!(found.run.code, Some(3));
}
