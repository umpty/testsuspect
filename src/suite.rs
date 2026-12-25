//! The tests of a suite, in the order in which they ran.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::ops::Range;

/// One test, as its runner names it.
#[derive(Debug, Clone)]
pub struct Test {
    /// The file, or what else the runner groups its tests by.
    pub file: String,
    pub name: String,
    /// How it is shown and given on the command line.
    pub label: String,
}

impl PartialEq for Test {
    fn eq(&self, other: &Self) -> bool {
        self.file == other.file && self.name == other.name
    }
}

impl Eq for Test {}

impl fmt::Display for Test {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.label)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    /// The test never came to an end.
    Hung,
    /// The runner ended in the middle of the test.
    Crashed,
}

impl Outcome {
    pub fn is_failure(self) -> bool {
        self != Self::Passed
    }
}

/// A test that ran, with what came of it.
#[derive(Debug, Clone)]
pub struct Entry {
    pub test: Test,
    /// Tests with the same worker ran in one process.
    pub worker: String,
    /// Nothing when the test started and did not end.
    pub outcome: Option<Outcome>,
    pub message: Option<String>,
}

/// What a runner reported about one run.
#[derive(Debug, Clone, Default)]
pub struct Log {
    pub entries: Vec<Entry>,
    /// Errors outside of tests, such as a file that does not load.
    pub problems: Vec<String>,
    /// The seed of an order that the runner drew itself.
    pub seed: Option<String>,
    /// The arguments that name tests or files.
    pub paths: Vec<String>,
    /// Whether tests ran at the same time.
    pub is_parallel: bool,
    /// The directory that files are named from, when that is not the current one.
    pub root: Option<String>,
    /// How the runner failed, when it did.
    pub failure: Option<String>,
    /// The version of the runner, when that makes a difference.
    pub version: Option<String>,
    places: HashMap<(String, String), usize>,
    skipped: HashSet<usize>,
}

impl Log {
    /// Notes that a test started. The first start gives its place in the order.
    pub fn start(&mut self, test: Test, worker: &str) {
        self.place(test, worker);
    }

    fn place(&mut self, test: Test, worker: &str) -> usize {
        let next = self.entries.len();
        let place = *self
            .places
            .entry((test.file.clone(), test.name.clone()))
            .or_insert(next);
        if place == next {
            self.entries.push(Entry {
                test,
                worker: worker.to_owned(),
                outcome: None,
                message: None,
            });
        }
        place
    }

    /// Notes how a test ended. A failure stays when the same name ends again.
    pub fn end(&mut self, test: Test, worker: &str, outcome: Outcome, message: Option<String>) {
        let place = self.place(test, worker);
        let entry = &mut self.entries[place];
        if entry.outcome.is_none_or(|before| !before.is_failure()) {
            entry.outcome = Some(outcome);
            entry.message = message;
        }
    }

    /// Notes that a test did not really run.
    pub fn skip(&mut self, test: Test) {
        let place = self.place(test, "");
        self.skipped.insert(place);
    }

    pub fn is_skipped(&self, test: &Test) -> bool {
        self.places
            .get(&(test.file.clone(), test.name.clone()))
            .is_some_and(|place| self.skipped.contains(place))
    }

    /// Notes that the tests of a file that did not end will not end any more.
    pub fn skip_open(&mut self, file: &str) {
        let open = self.entries.iter().enumerate();
        let open = open.filter(|(_, entry)| entry.outcome.is_none() && entry.test.file == file);
        self.skipped.extend(open.map(|(place, _)| place));
    }

    /// Notes that a test goes on after others that started later.
    pub fn resume(&mut self, test: Test, worker: &str) {
        if let Some(place) = self.places.remove(&(test.file.clone(), test.name.clone())) {
            self.skipped.insert(place);
        }
        self.place(test, worker);
    }

    /// Closes the log: drops what was skipped, and gives the tests without an end
    /// the outcome of the run that ended in them. Without one they are dropped too.
    pub fn settle(&mut self, outcome: Option<Outcome>) {
        let skipped = std::mem::take(&mut self.skipped);
        self.places.clear();
        let mut place = 0;
        self.entries.retain(|entry| {
            place += 1;
            entry.outcome.is_some() || outcome.is_some() && !skipped.contains(&(place - 1))
        });
        for entry in &mut self.entries {
            entry.outcome = entry.outcome.or(outcome);
        }
    }

    pub fn find(&self, test: &Test) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.test == *test)
    }
}

/// How much of a file is chosen.
#[derive(Debug, PartialEq, Eq)]
pub struct Chosen<'a> {
    pub file: &'a str,
    pub names: Vec<&'a str>,
    /// Whether these are all tests of the file that ran.
    pub is_whole: bool,
}

/// The tests that ran, in order.
#[derive(Debug, Clone, Default)]
pub struct Suite {
    pub tests: Vec<Test>,
}

impl Suite {
    pub fn new(log: &Log) -> Self {
        Self {
            tests: log.entries.iter().map(|entry| entry.test.clone()).collect(),
        }
    }

    /// The chosen tests by file, both in the order given.
    pub fn choose<'a>(&'a self, tests: &[&'a Test]) -> Vec<Chosen<'a>> {
        let mut sizes: HashMap<&str, usize> = HashMap::new();
        for test in &self.tests {
            *sizes.entry(&test.file).or_default() += 1;
        }
        let mut places: HashMap<&str, usize> = HashMap::new();
        let mut chosen: Vec<Chosen<'a>> = Vec::new();
        for test in tests {
            let place = *places.entry(&test.file).or_insert_with(|| {
                chosen.push(Chosen {
                    file: &test.file,
                    names: Vec::new(),
                    is_whole: false,
                });
                chosen.len() - 1
            });
            chosen[place].names.push(&test.name);
        }
        for file in &mut chosen {
            file.is_whole = sizes.get(file.file) == Some(&file.names.len());
        }
        chosen
    }

    /// The tests that ran in these files and are not chosen.
    pub fn others(&self, chosen: &[Chosen<'_>]) -> Vec<&Test> {
        let names: HashMap<&str, HashSet<&str>> = chosen
            .iter()
            .map(|file| (file.file, file.names.iter().copied().collect()))
            .collect();
        self.tests
            .iter()
            .filter(|test| {
                names
                    .get(test.file.as_str())
                    .is_some_and(|names| !names.contains(test.name.as_str()))
            })
            .collect()
    }
}

/// The runs of tests of one file that follow each other.
pub fn groups(tests: &[&Test]) -> Vec<Range<usize>> {
    let mut groups: Vec<Range<usize>> = Vec::new();
    for (place, test) in tests.iter().enumerate() {
        match groups.last_mut() {
            Some(group) if tests[group.start].file == test.file => group.end = place + 1,
            _ => groups.push(place..place + 1),
        }
    }
    groups
}

/// Brings the tests of each file together, files in the order of their first test.
pub fn by_file(entries: &mut [Entry]) {
    let mut places: HashMap<String, usize> = HashMap::new();
    for entry in entries.iter() {
        let next = places.len();
        places.entry(entry.test.file.clone()).or_insert(next);
    }
    entries.sort_by_key(|entry| places[&entry.test.file]);
}
