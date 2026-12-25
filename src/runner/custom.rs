//! Any other runner, through a command with a place for the tests.

use std::path::PathBuf;

/// Where a word of the command takes the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    /// The word is repeated for every test, with the test here.
    Each,
    /// All tests in one word, with this character between them.
    Joined(char),
    /// The path of a file with one test per line.
    List,
    /// The path that the runner writes its results to.
    Report,
}

/// A command in which `{}` stands for the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template(Vec<Vec<Part>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "the command has no place for the tests. Write {{}} where they go, or {{file}} for a file that lists them"
)]
pub struct NoPlace;

impl Template {
    pub fn parse(words: &[String]) -> Result<Self, NoPlace> {
        let words: Vec<Vec<Part>> = words.iter().map(|word| split(word)).collect();
        let is_place = |part: &Part| matches!(part, Part::Each | Part::Joined(_) | Part::List);
        if words.iter().flatten().any(is_place) {
            Ok(Self(words))
        } else {
            Err(NoPlace)
        }
    }

    pub fn has_report(&self) -> bool {
        self.0.iter().flatten().any(|part| *part == Part::Report)
    }

    /// The command for these tests.
    pub fn fill(&self, tests: &[&str], list: &str, report: &str) -> Vec<String> {
        let mut words = Vec::new();
        for parts in &self.0 {
            let fill = |tests: &[&str]| -> String {
                let parts = parts.iter().map(|part| match part {
                    Part::Text(text) => text.clone(),
                    Part::Each => tests.concat(),
                    Part::Joined(between) => tests.join(&between.to_string()),
                    Part::List => list.to_owned(),
                    Part::Report => report.to_owned(),
                });
                parts.collect()
            };
            if parts.contains(&Part::Each) {
                words.extend(tests.iter().map(|test| fill(&[test])));
            } else {
                words.push(fill(tests));
            }
        }
        words
    }

    /// Whether the command can be shown without a file that is gone afterwards.
    pub fn stands_alone(&self) -> bool {
        !self
            .0
            .iter()
            .flatten()
            .any(|part| matches!(part, Part::List | Part::Report))
    }
}

/// Finds the places in one word: `{}`, `{,}` with any one character that is no
/// letter or digit, `{file}` and `{junit}`.
fn split(word: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut rest = word;
    while let Some(start) = rest.find('{') {
        let found = rest[start..].find('}').and_then(|length| {
            let inside = &rest[start + 1..start + length];
            let mut characters = inside.chars();
            let part = match (inside, characters.next(), characters.next()) {
                ("file", ..) => Part::List,
                ("junit", ..) => Part::Report,
                ("", ..) => Part::Each,
                (_, Some(between), None) if !between.is_alphanumeric() => Part::Joined(between),
                _ => return None,
            };
            Some((part, start + length + 1))
        });
        let Some((part, end)) = found else {
            text.push_str(&rest[..=start]);
            rest = &rest[start + 1..];
            continue;
        };
        text.push_str(&rest[..start]);
        if !text.is_empty() {
            parts.push(Part::Text(std::mem::take(&mut text)));
        }
        parts.push(part);
        rest = &rest[end..];
    }
    text.push_str(rest);
    if !text.is_empty() || parts.is_empty() {
        parts.push(Part::Text(text));
    }
    parts
}

/// A command with its list of tests, and where its results are.
#[derive(Debug, Clone)]
pub struct Custom {
    pub template: Template,
    pub tests: Vec<String>,
    pub junit: Option<PathBuf>,
}
