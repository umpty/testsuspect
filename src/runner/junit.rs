//! Reads results in the XML format of `JUnit`, which nearly every runner can write.

use std::fs;
use std::io;
use std::path::Path;

use roxmltree::{Document, Node, ParsingOptions};

use crate::suite::{Log, Outcome, Test};

const LARGEST: u64 = 256 << 20;

/// Reads one report, or all `*.xml` files of a directory in the order of their names.
pub(crate) fn read(path: &Path, is_new: impl Fn(&Path) -> bool) -> io::Result<Log> {
    let mut paths = Vec::new();
    if path.is_dir() {
        for entry in fs::read_dir(path)? {
            let path = entry?.path();
            if path.extension().is_some_and(|extension| extension == "xml") {
                paths.push(path);
            }
        }
        paths.sort();
    } else if path.exists() {
        paths.push(path.to_path_buf());
    }
    let mut log = Log::default();
    for path in paths.into_iter().filter(|path| is_new(path)) {
        if path.metadata()?.len() > LARGEST {
            let message = format!("{} is larger than 256 MiB", path.display());
            return Err(io::Error::other(message));
        }
        let text = String::from_utf8_lossy(&fs::read(&path)?).into_owned();
        if let Err(error) = add(&text, &mut log) {
            log.problems.push(format!("{}: {error}", path.display()));
        }
    }
    Ok(log)
}

fn add(text: &str, log: &mut Log) -> Result<(), roxmltree::Error> {
    let options = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(text, options)?;
    for case in document
        .descendants()
        .filter(|node| node.has_tag_name("testcase"))
    {
        let name = case.attribute("name").unwrap_or_default();
        let class = case
            .attribute("classname")
            .or_else(|| case.attribute("file"))
            .unwrap_or_default();
        let named = Test {
            file: class.into(),
            name: name.into(),
            label: format!("{class} {name}").trim().into(),
        };
        let child = |names: &[&str]| {
            case.children()
                .find(|node| names.contains(&node.tag_name().name()))
        };
        if let Some(failure) = child(&["failure", "error"]) {
            log.end(named, "", Outcome::Failed, Some(message(failure)));
        } else if child(&["skipped"]).is_some() {
            log.skip(named);
        } else {
            log.end(named, "", Outcome::Passed, None);
        }
    }
    Ok(())
}

fn message(failure: Node<'_, '_>) -> String {
    let message = failure.attribute("message").or_else(|| failure.text());
    message.unwrap_or_default().trim().to_owned()
}
