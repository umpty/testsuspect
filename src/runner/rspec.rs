use std::fs;
use std::io;

use super::words::{inserted, without_flags, without_values};
use super::{Call, Order, Runner, Workspace, report};
use crate::suite::{Log, Suite, Test};

const FORMATTER: &str = include_str!("assets/testsuspect_rspec.rb");
/// Options that are followed by a value.
const VALUES: [&str; 24] = [
    "-I",
    "-r",
    "--require",
    "-O",
    "--options",
    "--order",
    "--seed",
    "-f",
    "--format",
    "-o",
    "--out",
    "--deprecation-out",
    "-P",
    "--pattern",
    "--exclude-pattern",
    "-e",
    "--example",
    "-E",
    "--example-matches",
    "-t",
    "--tag",
    "--default-path",
    "--failure-exit-code",
    "--error-exit-code",
];

/// `RSpec` runs files in the order they are given. Within a file the order is that of
/// the file, or the one that a seed gives, also for a part of the examples.
pub(super) struct Rspec {
    /// The command up to `rspec`.
    start: Vec<String>,
    options: Vec<String>,
    paths: Vec<String>,
    seed: Option<String>,
}

impl Rspec {
    pub(super) fn new(words: &[String], last: usize) -> Self {
        let (mut options, mut paths) = (Vec::new(), Vec::new());
        let mut rest = words[last + 1..].iter();
        while let Some(word) = rest.next() {
            if VALUES.contains(&word.as_str()) {
                options.push(word.clone());
                options.extend(rest.next().cloned());
            } else if word.starts_with('-') {
                options.push(word.clone());
            } else {
                paths.push(word.clone());
            }
        }
        Self {
            start: words[..=last].to_vec(),
            options,
            paths,
            seed: None,
        }
    }

    fn call(&self, workspace: &Workspace, options: &[String], paths: &[String]) -> Call {
        let words = [&self.start[..], options, paths].concat();
        Self::reported(workspace, &words, self.start.len() + options.len())
    }

    /// Adds the report before the paths, which begin at this place.
    fn reported(workspace: &Workspace, words: &[String], paths: usize) -> Call {
        let formatter = workspace.directory.join("testsuspect_rspec.rb");
        let added = [
            "--require".into(),
            formatter.display().to_string(),
            "--format".into(),
            "progress".into(),
            "--format".into(),
            "TestsuspectFormatter".into(),
            "--out".into(),
            workspace.directory.join("ignored").display().to_string(),
        ];
        Call {
            words: inserted(words, paths, added),
            environment: vec![("TESTSUSPECT_REPORT", workspace.files.report.clone().into())],
            inputs: Vec::new(),
        }
    }

    fn chosen(&self, suite: &Suite, tests: &[&Test]) -> (Vec<String>, Vec<String>) {
        let names = ["--fail-fast", "--next-failure", "--only-failures", "-n"];
        let mut options = without_flags(&self.options, &names);
        // A format that went to a file is about the whole suite.
        options = without_values(&options, &["--out", "-o"]);
        if let Some(seed) = &self.seed {
            options = without_values(&options, &["--seed", "--order"]);
            options.push("--seed".into());
            options.push(seed.clone());
        }
        let paths = suite.choose(tests).into_iter().map(|file| {
            if file.is_whole {
                return file.file.to_owned();
            }
            let names = file.names.iter().map(|name| name.trim_matches(['[', ']']));
            format!("{}[{}]", file.file, names.collect::<Vec<_>>().join(","))
        });
        (options, paths.collect())
    }
}

impl Runner for Rspec {
    fn order(&self) -> Order {
        Order::Files
    }

    fn install(&self, workspace: &Workspace) -> io::Result<()> {
        fs::write(workspace.directory.join("testsuspect_rspec.rb"), FORMATTER)
    }

    fn whole(&self, workspace: &Workspace, seed: Option<u32>) -> Call {
        let mut options = self.options.clone();
        if let Some(seed) = seed {
            options.push("--order".into());
            options.push(format!("random:{seed}"));
        }
        self.call(workspace, &options, &self.paths)
    }

    fn only(&self, workspace: &Workspace, suite: &Suite, tests: &[&Test]) -> Call {
        let (options, paths) = self.chosen(suite, tests);
        let mut call = self.call(workspace, &options, &paths);
        call.environment.push(("TESTSUSPECT_ONLY", "1".into()));
        call
    }

    fn plain(&self, suite: &Suite, tests: &[&Test]) -> Option<Vec<String>> {
        let (options, paths) = self.chosen(suite, tests);
        Some([self.start.clone(), options, paths].concat())
    }

    fn reporting(&self, workspace: &Workspace, words: &[String]) -> Call {
        Self::reported(workspace, words, self.start.len())
    }

    fn learn(&mut self, log: &Log) {
        self.seed.clone_from(&log.seed);
    }

    fn read(&self, workspace: &Workspace) -> io::Result<Log> {
        report::read(&workspace.files.report, |file, name, title| {
            let id = format!("{file}{name}");
            match title {
                Some(title) => format!("{id} {title}"),
                None => id,
            }
        })
    }

    fn parse(&self, label: &str) -> Test {
        let id = label.find(']').map_or(label, |end| &label[..=end]);
        let (file, name) = id.split_at(id.find('[').unwrap_or(id.len()));
        Test {
            file: file.into(),
            name: name.into(),
            label: label.into(),
        }
    }
}
