use crate::common::{Project, installed, numbered};

/// A suite in a project where Jest, Vitest and Mocha are installed.
fn project(files: &[(&str, &str)]) -> Option<Project> {
    let packages = installed("js")?.join("node_modules");
    let project = Project::new(files);
    project.link(&packages, "node_modules");
    project.write("package.json", "{\"name\": \"suite\"}");
    Some(project)
}

fn many(count: usize) -> String {
    numbered(
        count,
        "test('filler #', () => {})
",
    )
}

fn vitest(content: &str) -> String {
    format!(
        "import {{ describe, expect, test }} from 'vitest'\nimport fs from 'node:fs'\n{content}"
    )
}

fn jest(content: &str) -> String {
    format!("const fs = require('node:fs')\n{content}")
}

const INSIDE: &str = "\
describe('group (a|b)', () => {
  test('sets $x', () => { globalThis.dirty = 1 })
  test('other', () => {})
})
test('victim', () => { expect(globalThis.dirty).toBeUndefined() })
test('after', () => {})
test.skip('never', () => {})
";

const WRITES: &str =
    "test('writes', () => { fs.writeFileSync('left', '') })\ntest('n', () => {})\n";
const READS: &str = "test('reads', () => { expect(fs.existsSync('left')).toBe(false) })\n";

#[test]
fn jest_shows_a_polluter_in_the_same_file() {
    let Some(project) = project(&[
        ("a.test.js", &many(5)),
        ("b.test.js", INSIDE),
        ("c.test.js", &many(5)),
    ]) else {
        return;
    };
    let found = project.find(&["node_modules/.bin/jest", "."]);
    assert_eq!(
        found.lines(),
        ["b.test.js > victim failed: caused, b.test.js > group (a|b) sets $x"]
    );
    assert_eq!(
        found.command(),
        [
            "node_modules/.bin/jest",
            "--runTestsByPath",
            "b.test.js",
            "-t",
            r"^(group \(a\|b\) sets \$x|victim)$"
        ]
    );
}

#[test]
fn vitest_shows_a_polluter_in_the_same_file() {
    let Some(project) = project(&[
        ("a.test.mjs", &vitest(&many(5))),
        ("b.test.mjs", &vitest(INSIDE)),
    ]) else {
        return;
    };
    let found = project.find(&["node_modules/.bin/vitest", "run"]);
    assert_eq!(
        found.lines(),
        ["b.test.mjs > victim failed: caused, b.test.mjs > group (a|b) > sets $x"]
    );
    assert_eq!(
        found.command(),
        [
            "node_modules/.bin/vitest",
            "run",
            "b.test.mjs",
            "-t",
            r"^(group \(a\|b\) > sets \$x|victim)$"
        ]
    );
}

#[test]
fn a_polluter_in_another_file_is_shown_by_this_program() {
    for (program, extension) in [("jest", "js"), ("vitest", "mjs")] {
        let wrap = if program == "jest" { jest } else { vitest };
        let names = ["a", "b", "c", "d", "z"].map(|name| format!("{name}.test.{extension}"));
        let contents = [&many(3), WRITES, &many(3), &many(3), READS].map(wrap);
        let files: Vec<(&str, &str)> = names
            .iter()
            .map(String::as_str)
            .zip(contents.iter().map(String::as_str))
            .collect();
        let Some(project) = project(&files) else {
            return;
        };
        let program = format!("node_modules/.bin/{program}");
        let mut arguments = vec!["--reset", "rm -f left", "--shuffle", "30", &program];
        if extension == "mjs" {
            arguments.push("run");
        }
        let found = project.find(&arguments);
        assert_eq!(
            found.lines(),
            [format!(
                "z.test.{extension} > reads failed: caused, b.test.{extension} > writes"
            )]
        );
        let command = found.command();
        assert_eq!(command[..2], ["testsuspect", "run"]);
        std::fs::remove_file(project.path("left")).ok();
        let arguments: Vec<&str> = command[1..].iter().map(String::as_str).collect();
        let run = project.run(&arguments);
        assert_eq!(run.code, Some(1), "{run:?}");
        std::fs::remove_file(project.path("left")).unwrap();
    }
}

#[test]
fn a_seeded_order_within_a_file_is_kept() {
    let Some(project) = project(&[("b.test.js", INSIDE), ("c.test.mjs", &vitest(INSIDE))]) else {
        return;
    };
    let failing = |arguments: &[&str]| {
        let seeds = 1..40;
        let mut found = seeds.map(|seed| {
            let seed = format!("{seed}");
            let arguments: Vec<String> = arguments
                .iter()
                .map(|word| word.replace("SEED", &seed))
                .collect();
            let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
            let run = project.run(&[&["find", "--json", "-q"], &arguments[..]].concat());
            (run.code, run.stdout)
        });
        found.find(|(code, _)| *code == Some(1)).unwrap().1
    };
    let jest = failing(&[
        "node_modules/.bin/jest",
        "b.test.js",
        "--randomize",
        "--seed=SEED",
    ]);
    assert!(
        jest.contains("\"verdict\":\"caused\"") && jest.contains("--randomize"),
        "{jest}"
    );
    let vitest = failing(&[
        "node_modules/.bin/vitest",
        "run",
        "c.test.mjs",
        "--sequence.shuffle.tests",
        "--sequence.seed=SEED",
    ]);
    assert!(vitest.contains("\"verdict\":\"caused\""), "{vitest}");
}

#[test]
fn a_file_that_does_not_load_is_an_error() {
    let Some(project) = project(&[("a.test.js", "nonsense("), ("b.test.mjs", "nonsense(")]) else {
        return;
    };
    let run = project.run(&["find", "node_modules/.bin/jest", "a.test.js"]);
    assert_eq!(run.code, Some(3));
    assert!(
        run.stderr.contains("cannot run a.test.js"),
        "{}",
        run.stderr
    );
    let run = project.run(&["find", "node_modules/.bin/vitest", "run", "b.test.mjs"]);
    assert_eq!(run.code, Some(3));
    assert!(
        run.stderr.contains("cannot run b.test.mjs"),
        "{}",
        run.stderr
    );
}

#[test]
fn mocha_goes_through_the_general_mode() {
    let Some(project) = project(&[
        ("t/a.js", "it('a', () => {})"),
        (
            "t/b.js",
            "it('b', () => { globalThis.dirty = 1; throw new Error('mine') })",
        ),
        ("t/c.js", "it('c', () => {})"),
        (
            "t/z.js",
            "it('z', () => { if (globalThis.dirty) throw new Error('dirty') })",
        ),
        ("list", "t/a.js\nt/b.js\nt/c.js\nt/z.js\n"),
    ]) else {
        return;
    };
    let found = project.find(&[
        "--tests",
        "list",
        "--test",
        "t/z.js",
        "node_modules/.bin/mocha",
        "--reporter",
        "xunit",
        "--reporter-option",
        "output={junit}",
        "{}",
    ]);
    assert_eq!(found.lines(), ["t/z.js failed: caused, t/b.js"]);
    assert!(
        found.finding()["message"]
            .as_str()
            .unwrap()
            .contains("dirty")
    );
}

#[test]
fn a_test_that_skips_itself_did_not_crash() {
    let skips =
        "test('skips', ({ skip }) => { skip() })\ntest('fails', () => { expect(1).toBe(2) })\n";
    let Some(project) = project(&[("a.test.mjs", &vitest(skips))]) else {
        return;
    };
    let found = project.find(&["node_modules/.bin/vitest", "run"]);
    assert_eq!(found.lines(), ["a.test.mjs > fails failed: always"]);
}

#[test]
fn a_random_order_within_a_file_is_repeated() {
    let source = "let dirty = 0\ntest('victim', () => { expect(dirty).toBe(0) })\n\
                  test('sets', () => { dirty = 1 })\n";
    let Some(project) = project(&[("a.test.mjs", &vitest(source))]) else {
        return;
    };
    let found = project.find(&["--shuffle", "30", "node_modules/.bin/vitest", "run"]);
    assert_eq!(
        found.lines(),
        ["a.test.mjs > victim failed: caused, a.test.mjs > sets"]
    );
    assert!(
        found
            .command()
            .contains(&"--sequence.shuffle.tests".to_owned())
    );
}

#[test]
fn a_script_that_starts_the_runner_gets_the_options_after_the_dashes() {
    let Some(project) = project(&[("a.test.js", INSIDE)]) else {
        return;
    };
    project.write(
        "package.json",
        "{\"name\": \"suite\", \"scripts\": {\"test\": \"jest\"}}",
    );
    let arguments = ["--runner", "jest", "npm", "test", "--", "--bail", "1"];
    let found = project.find(&arguments);
    assert_eq!(
        found.lines(),
        ["a.test.js > victim failed: caused, a.test.js > group (a|b) sets $x"]
    );
    assert_eq!(
        found.command()[..4],
        ["npm", "test", "--", "--runTestsByPath"]
    );
}

#[test]
fn names_that_mean_something_to_a_shell_or_a_terminal_are_harmless() {
    let name = "it's\\n\\u001b[31mred $(touch pwned) `touch pwned` ^$.*|/";
    let source = format!("test(\"{name}\", () => {{ globalThis.dirty = 1 }})\n");
    let victim = "test('vic\\ntim', () => { expect(globalThis.dirty).toBeUndefined() })\n";
    let Some(project) = project(&[("a.test.js", &(source + victim))]) else {
        return;
    };
    let run = project.run(&["find", "--verbose", "node_modules/.bin/jest"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let is_bad = |c: char| c.is_control() && c != '\n';
    assert!(!run.stdout.contains(is_bad), "{:?}", run.stdout);
    assert!(!run.stderr.contains(is_bad), "{:?}", run.stderr);
    assert!(
        run.stdout
            .starts_with("a.test.js > vic\\ntim fails after a.test.js > it's\\nred")
    );
    let command = run.stdout.split_once("show it    ").unwrap().1;
    let output = std::process::Command::new("bash")
        .current_dir(project.path(""))
        .args(["-c", command])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(!project.path("pwned").exists());
}

const THEME: &str = "test('sets the theme', () => { globalThis.dirty = 1 })\n";
const LIGHT: &str = "test('starts light', () => { expect(globalThis.dirty).toBeUndefined() })\n";

#[test]
fn a_test_of_the_same_name_in_another_file_is_not_blamed() {
    for (program, wrap) in [("jest", jest as fn(&str) -> String), ("vitest", vitest)] {
        let extension = if program == "jest" { "js" } else { "mjs" };
        let both = wrap(&format!("{THEME}{LIGHT}{}", many(2)));
        let (one, two) = (
            format!("Settings.test.{extension}"),
            format!("Zoom.test.{extension}"),
        );
        let Some(project) = project(&[(&one, &both), (&two, &both)]) else {
            return;
        };
        let mut command = vec![format!("node_modules/.bin/{program}")];
        command.extend((program == "vitest").then(|| "run".to_owned()));
        let command: Vec<&str> = command.iter().map(String::as_str).collect();
        let found = project.find(&command);
        let mut lines = found.lines();
        lines.sort();
        let line =
            |file: &str| format!("{file} > starts light failed: caused, {file} > sets the theme");
        assert_eq!(lines, [line(&one), line(&two)]);
    }
}

#[test]
fn a_cause_that_always_runs_with_its_namesake_is_named_with_it() {
    let writes = "test('writes', () => { fs.writeFileSync('left', '') })\n";
    let Some(project) = project(&[
        ("a.test.js", &jest(&(writes.to_owned() + &many(2)))),
        (
            "z.test.js",
            &jest(&("test('writes', () => {})\n".to_owned() + &many(2) + READS)),
        ),
    ]) else {
        return;
    };
    let found = project.find(&[
        "--reset",
        "rm -f left",
        "--shuffle",
        "20",
        "node_modules/.bin/jest",
        "--runInBand",
    ]);
    assert_eq!(
        found.lines(),
        ["z.test.js > reads failed: caused, a.test.js > writes, z.test.js > writes"]
    );
    assert_eq!(found.finding()["tied"][0], "z.test.js > writes");
}

#[test]
fn both_tests_of_one_name_are_seen() {
    let twice = "test('same', () => {})\ntest('same', () => { expect(1).toBe(2) })\n";
    let Some(project) = project(&[("a.test.js", twice)]) else {
        return;
    };
    let found = project.find(&["node_modules/.bin/jest"]);
    assert_eq!(found.lines(), ["a.test.js > same failed: always"]);
}

#[test]
fn a_leak_that_only_the_runner_reports_is_an_error() {
    let leaks = "test('a', () => { setTimeout(() => { throw new Error('late') }, 20) })\n\
                 test('b', () => new Promise((done) => setTimeout(done, 100)))\n";
    let Some(project) = project(&[("a.test.mjs", &vitest(leaks))]) else {
        return;
    };
    let run = project.run(&["find", "node_modules/.bin/vitest", "run"]);
    assert_eq!((run.code, run.stdout.as_str()), (Some(3), ""), "{run:?}");
    assert!(
        run.stderr.contains("but none of its 2 tests did"),
        "{run:?}"
    );
}

#[test]
fn the_command_runs_a_file_whose_name_is_a_pattern() {
    let Some(project) = project(&[("pages/[id].test.js", INSIDE), ("i.test.js", &many(1))]) else {
        return;
    };
    let found = project.find(&["node_modules/.bin/jest"]);
    let command = found.command();
    assert_eq!(command[1..3], ["--runTestsByPath", "pages/[id].test.js"]);
    let output = std::process::Command::new(project.path(&command[0]))
        .current_dir(project.path(""))
        .args(&command[1..])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("1 failed"), "{text}");
}

#[test]
fn the_command_keeps_the_values_of_options() {
    let Some(project) = project(&[("a.test.mjs", &vitest(INSIDE)), ("deep/x", "")]) else {
        return;
    };
    let mut command = project.command(&[
        "find",
        "--json",
        "../node_modules/.bin/vitest",
        "run",
        "--root",
        "..",
    ]);
    let output = command.current_dir(project.path("deep")).output().unwrap();
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let command = document["findings"][0]["command"].as_array().unwrap();
    let words: Vec<&str> = command.iter().map(|word| word.as_str().unwrap()).collect();
    assert_eq!(
        words[..4],
        ["../node_modules/.bin/vitest", "run", "--root", ".."]
    );
    let output = std::process::Command::new(project.path("node_modules/.bin/vitest"))
        .current_dir(project.path("deep"))
        .args(&words[1..])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("1 failed"), "{words:?}: {text}");
}
