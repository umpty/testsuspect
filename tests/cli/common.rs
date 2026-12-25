use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

pub(crate) const BINARY: &str = env!("CARGO_BIN_EXE_testsuspect");

/// Where `tests/runners/install.sh` put the files of a language. Nothing when the
/// machine does not have the language. A machine of CI with Linux has all of them.
pub(crate) fn installed(name: &str) -> Option<PathBuf> {
    let program = Path::new(BINARY).ancestors();
    let place = program
        .map(|directory| directory.join("runners").join(name))
        .find(|place| place.join("installed").exists());
    if place.is_none() {
        assert!(
            std::env::var_os("CI").is_none() || !cfg!(target_os = "linux"),
            "{name} is not installed, run make setup"
        );
        println!("left out, because {name} is not installed");
    }
    place
}

/// Repeats a line, with a number in place of `#`.
pub(crate) fn numbered(count: usize, line: &str) -> String {
    let numbers = (0..count).map(|number| line.replace('#', &number.to_string()));
    numbers.collect()
}

/// A project with a test suite.
pub(crate) struct Project {
    directory: TempDir,
    environment: Vec<(String, String)>,
}

impl Project {
    pub(crate) fn new(files: &[(&str, &str)]) -> Self {
        let project = Self {
            directory: TempDir::new().unwrap(),
            environment: Vec::new(),
        };
        for (path, content) in files {
            project.write(path, content);
        }
        project
    }

    pub(crate) fn path(&self, path: impl AsRef<Path>) -> PathBuf {
        self.directory.path().join(path)
    }

    pub(crate) fn write(&self, path: &str, content: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    pub(crate) fn link(&self, target: &Path, name: &str) {
        std::os::unix::fs::symlink(target, self.path(name)).unwrap();
    }

    pub(crate) fn set(&mut self, name: &str, value: impl Into<String>) {
        self.environment.push((name.into(), value.into()));
    }

    pub(crate) fn variable(&self, name: &str) -> String {
        let mut all = self.environment.iter();
        all.find(|(other, _)| other == name).unwrap().1.clone()
    }

    pub(crate) fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(BINARY);
        command
            .current_dir(self.directory.path())
            .envs(self.environment.iter().map(|(name, value)| (name, value)))
            .args(arguments);
        // What the tests of this program run under is not for the suites it runs.
        for name in [
            "CARGO_TARGET_DIR",
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER",
            "CI",
        ] {
            command.env_remove(name);
        }
        command
    }

    pub(crate) fn run(&self, arguments: &[&str]) -> Run {
        Run::from(self.command(arguments).output().unwrap())
    }

    /// Runs `find --json` and reads the document.
    pub(crate) fn find(&self, arguments: &[&str]) -> Found {
        let run = self.run(&[&["find", "--json"], arguments].concat());
        let document =
            serde_json::from_str(&run.stdout).unwrap_or_else(|error| panic!("{error}: {run:#?}"));
        Found { run, document }
    }
}

/// What a finished run left behind.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl From<Output> for Run {
    fn from(output: Output) -> Self {
        Self {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

pub(crate) struct Found {
    pub(crate) run: Run,
    pub(crate) document: Value,
}

impl Found {
    /// One line for each finding: the outcome, the test, the verdict and the causes.
    pub(crate) fn lines(&self) -> Vec<String> {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let findings = self.document["findings"].as_array().unwrap();
        findings
            .iter()
            .map(|finding| {
                let mut line = format!(
                    "{} {}: {}",
                    text(&finding["test"]),
                    text(&finding["outcome"]),
                    text(&finding["verdict"])
                );
                for cause in finding["causes"].as_array().unwrap() {
                    write!(line, ", {}", text(cause)).unwrap();
                }
                line
            })
            .collect()
    }

    pub(crate) fn finding(&self) -> &Value {
        &self.document["findings"][0]
    }

    /// The command that shows the first finding.
    pub(crate) fn command(&self) -> Vec<String> {
        let command = self.finding()["command"].as_array().unwrap();
        command
            .iter()
            .map(|word| word.as_str().unwrap().to_owned())
            .collect()
    }
}
