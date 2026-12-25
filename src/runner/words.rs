//! Takes options out of a command line.

/// Removes options, given as `--name value`, `--name=value` or, for one letter,
/// `-nvalue`. Words after `--` stay.
pub(super) fn without_values(words: &[String], names: &[&str]) -> Vec<String> {
    let mut kept = Vec::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if word == "--" {
            kept.push(word.clone());
            kept.extend(words.cloned());
            break;
        }
        if names.contains(&word.as_str()) {
            words.next();
            continue;
        }
        let is_joined = names.iter().any(|name| {
            word.strip_prefix(name).is_some_and(|rest| {
                rest.starts_with('=') || (!name.starts_with("--") && name.len() == 2)
            })
        });
        if !is_joined {
            kept.push(word.clone());
        }
    }
    kept
}

/// Removes options without a value. Words after `--` stay.
pub(super) fn without_flags(words: &[String], names: &[&str]) -> Vec<String> {
    let end = words
        .iter()
        .position(|word| word == "--")
        .unwrap_or(words.len());
    let is_named = |word: &String| {
        let name = word.split_once('=').map_or(word.as_str(), |(name, _)| name);
        names.contains(&name)
    };
    words
        .iter()
        .enumerate()
        .filter(|(place, word)| *place >= end || !is_named(word))
        .map(|(_, word)| word.clone())
        .collect()
}

/// Puts words behind the ones that start the runner.
pub(super) fn inserted(
    words: &[String],
    start: usize,
    added: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut all = words[..start].to_vec();
    all.extend(added);
    all.extend_from_slice(&words[start..]);
    all
}

/// Removes the given words, each once, the last ones first.
pub(super) fn without_words(words: &[String], removed: &[String]) -> Vec<String> {
    let mut kept = words.to_vec();
    for word in removed.iter().rev() {
        if let Some(place) = kept.iter().rposition(|other| other == word) {
            kept.remove(place);
        }
    }
    kept
}

/// Adds words before a `--`, or at the end.
pub(super) fn with(words: &[String], added: impl IntoIterator<Item = String>) -> Vec<String> {
    let end = words
        .iter()
        .position(|word| word == "--")
        .unwrap_or(words.len());
    let mut all = words[..end].to_vec();
    all.extend(added);
    all.extend_from_slice(&words[end..]);
    all
}
