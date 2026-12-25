use crate::common::{Project, installed};

const SETTINGS: &str = "<phpunit bootstrap=\"vendor/autoload.php\"><testsuites><testsuite name=\"all\">\
                        <directory>tests</directory></testsuite></testsuites></phpunit>";

fn project(files: &[(&str, &str)]) -> Option<Project> {
    let packages = installed("php")?.join("vendor");
    let project = Project::new(files);
    // Pest looks for the project next to its own files.
    let copied = std::process::Command::new("cp")
        .arg("-R")
        .args([packages, project.path("vendor")])
        .status();
    assert!(copied.unwrap().success());
    project.write("composer.json", "{}");
    project.write("phpunit.xml", SETTINGS);
    Some(project)
}

fn class(name: &str, methods: &str) -> String {
    format!(
        "<?php\nuse PHPUnit\\Framework\\TestCase;\nuse PHPUnit\\Framework\\Attributes\\DataProvider;\n\
         final class {name} extends TestCase {{\n{methods}\n}}\n"
    )
}

const PASSES: &str = "function testOne(): void { $this->assertTrue(true); }\n\
                      function testTwo(): void { $this->assertTrue(true); }";
const POLLUTES: &str = "\
#[DataProvider('data')] function testData(int $x): void {
  if ($x === 2) putenv('DIRTY=1');
  $this->assertGreaterThan(0, $x);
}
static function data(): array { return ['a b' => [1], \"it's (2)/|\" => [2], [3]]; }";
const VICTIM: &str =
    "function testClean(): void { $this->assertFalse(getenv('DIRTY'), \"it's dirty\"); }";

#[test]
fn phpunit_keeps_its_order_and_shows_a_data_set() {
    let Some(project) = project(&[
        ("tests/ATest.php", &class("ATest", PASSES)),
        ("tests/BTest.php", &class("BTest", POLLUTES)),
        ("tests/CTest.php", &class("CTest", PASSES)),
        ("tests/ZTest.php", &class("ZTest", VICTIM)),
    ]) else {
        return;
    };
    let found = project.find(&["php", "vendor/bin/phpunit"]);
    assert_eq!(
        found.lines(),
        ["ZTest::testClean failed: caused, BTest::testData with data set \"it's (2)/|\""]
    );
    assert!(
        found.finding()["message"]
            .as_str()
            .unwrap()
            .starts_with("it's dirty")
    );
    assert_eq!(
        found.command()[2..],
        [
            "--filter",
            r#"/^(BTest::testData with data set "it's \(2\)\/\|"|ZTest::.*)$/s"#
        ]
    );
}

#[test]
fn phpunit_repeats_a_random_order() {
    let Some(project) = project(&[
        ("tests/ATest.php", &class("ATest", VICTIM)),
        ("tests/BTest.php", &class("BTest", POLLUTES)),
        ("tests/CTest.php", &class("CTest", PASSES)),
    ]) else {
        return;
    };
    let found = project.find(&["--shuffle", "30", "php", "vendor/bin/phpunit"]);
    assert_eq!(
        found.lines(),
        ["ATest::testClean failed: caused, BTest::testData with data set \"it's (2)/|\""]
    );
    let command = found.command();
    assert!(
        command.contains(&"--order-by=random".to_owned()),
        "{command:?}"
    );
}

#[test]
fn pest_is_filtered_by_description() {
    let Some(project) = project(&[
        ("tests/Pest.php", "<?php\n"),
        (
            "tests/ATest.php",
            "<?php\nit('is_fine', fn () => expect(true)->toBeTrue());\n",
        ),
        (
            "tests/BTest.php",
            "<?php\ndescribe('group (x|y)', function () {\n  test(\"it's 'two'\", function () {\n    \
             putenv('DIRTY=1');\n    expect(true)->toBeTrue();\n  });\n  \
             test('other', fn () => expect(true)->toBeTrue());\n});\n",
        ),
        (
            "tests/ZTest.php",
            "<?php\nit('is clean', fn () => expect(getenv('DIRTY'))->toBeFalse());\n",
        ),
    ]) else {
        return;
    };
    let found = project.find(&["php", "vendor/bin/pest", "--parallel"]);
    let lines = found.lines();
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].starts_with("Tests\\ZTest::it is clean failed: caused, Tests\\BTest::group"),
        "{lines:?}"
    );
    let tried = &found.command();
    assert_eq!(tried[2], "--filter");
}
