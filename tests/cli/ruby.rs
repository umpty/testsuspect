use crate::common::{Project, installed};

fn project(files: &[(&str, &str)]) -> Option<Project> {
    let gems = installed("ruby")?.join("");
    let mut project = Project::new(files);
    project.set("GEM_HOME", gems.display().to_string());
    project.set("GEM_PATH", gems.display().to_string());
    project.set(
        "PATH",
        format!(
            "{}:{}",
            gems.join("bin").display(),
            std::env::var("PATH").unwrap()
        ),
    );
    Some(project)
}

const PENDING: &str = "it(\"later\") { pending; raise \"no\" }\nxit(\"never\") { }";

fn describe(name: &str, examples: &str) -> String {
    format!("RSpec.describe \"{name}\" do\n{examples}\nend\n")
}

const PASSES: &str = "it(\"one\") { }\nit(\"two\") { }";
const POLLUTES: &str =
    "it(\"one\") { }\ncontext(\"in\") { it(\"sets\") { $dirty = 1 } }\nit(\"n\") { }";
const VICTIM: &str =
    "it(\"is clean\") { expect($dirty).to be_nil }\nit(\"needs\") { expect($dirty).to eq 1 }";

fn suite() -> Option<Project> {
    project(&[
        ("spec/a_spec.rb", &describe("a", PASSES)),
        ("spec/b_spec.rb", &describe("b", POLLUTES)),
        ("spec/c_spec.rb", &describe("c", PASSES)),
        ("spec/d_spec.rb", &describe("d", PENDING)),
        ("spec/z_spec.rb", &describe("z", VICTIM)),
    ])
}

#[test]
fn rspec_shows_a_polluter_with_its_own_arguments() {
    let Some(project) = suite() else {
        return;
    };
    let found = project.find(&["rspec", "--format", "documentation", "spec"]);
    assert_eq!(
        found.lines(),
        ["./spec/z_spec.rb[1:1] z is clean failed: caused, ./spec/b_spec.rb[1:2:1] b in sets"]
    );
    assert_eq!(
        found.command(),
        [
            "rspec",
            "--format",
            "documentation",
            "./spec/b_spec.rb[1:2:1]",
            "./spec/z_spec.rb[1:1]"
        ]
    );
    let found = project.find(&["--test", "z needs", "rspec"]);
    assert_eq!(
        found.lines(),
        ["./spec/z_spec.rb[1:2] z needs passed: caused, ./spec/b_spec.rb[1:2:1] b in sets"]
    );
}

#[test]
fn rspec_repeats_a_random_order() {
    let files = [(
        "spec/b_spec.rb",
        describe("b", &format!("{VICTIM}\n{POLLUTES}")),
    )];
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let Some(project) = project(&files) else {
        return;
    };
    project.write(
        "spec/b_spec.rb",
        &describe(
            "b",
            "it(\"is clean\") { expect($dirty).to be_nil }\nit(\"sets\") { $dirty = 1 }",
        ),
    );
    let found = project.find(&["--shuffle", "30", "rspec"]);
    assert_eq!(
        found.lines(),
        ["./spec/b_spec.rb[1:1] b is clean failed: caused, ./spec/b_spec.rb[1:2] b sets"]
    );
    assert!(found.command().contains(&"--seed".to_owned()));
}

#[test]
fn a_spec_that_does_not_load_is_an_error() {
    let Some(project) = project(&[("spec/a_spec.rb", "nonsense")]) else {
        return;
    };
    let run = project.run(&["find", "rspec"]);
    assert_eq!(run.code, Some(3));
    assert!(run.stderr.contains("nonsense"), "{}", run.stderr);
}

#[test]
fn the_seed_is_given_once_and_the_report_of_the_suite_stays() {
    let sets = "it(\"is clean\") { expect($dirty).to be_nil }\nit(\"sets\") { $dirty = 1 }";
    let Some(project) = project(&[("spec/b_spec.rb", &describe("b", sets))]) else {
        return;
    };
    let seeds = (1..40).map(|seed| format!("random:{seed}"));
    let find = |order: &str| {
        project.find(&[
            "rspec", "--order", order, "--format", "json", "--out", "all.json",
        ])
    };
    let mut found = seeds.map(|order| find(&order));
    let found = found.find(|found| found.run.code == Some(1)).unwrap();
    let command = found.command();
    let orders = command
        .iter()
        .filter(|word| *word == "--seed" || *word == "--order");
    assert_eq!(orders.count(), 1, "{command:?}");
    let report = std::fs::read_to_string(project.path("all.json")).unwrap();
    assert!(report.contains("\"example_count\":2"), "{report}");
}

#[test]
fn rspec_that_fails_after_its_examples_is_an_error() {
    let source = "at_exit { exit!(4) }\n".to_owned() + &describe("a", PASSES);
    let Some(project) = project(&[("spec/a_spec.rb", &source)]) else {
        return;
    };
    let run = project.run(&["find", "rspec"]);
    assert_eq!((run.code, run.stdout.as_str()), (Some(3), ""), "{run:?}");
    assert!(
        run.stderr
            .contains("exit code 4, but none of its 2 tests did"),
        "{run:?}"
    );
}
