//! Regular expressions that match exact names.

/// Longer patterns than this are written as what they leave out, if that is shorter.
const LONG: usize = 8 << 10;

/// Escapes the characters that mean something in the regular expressions of
/// JavaScript, PHP and Go.
pub(super) fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if r"\^$.|?*+()[]{}/".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// A pattern that matches one of the patterns completely.
pub(super) fn any_of(patterns: &[String]) -> String {
    match patterns {
        [one] => format!("^{one}$"),
        _ => format!("^({})$", patterns.join("|")),
    }
}

/// A pattern that matches what is wanted, or everything but the rest when that is
/// much shorter. Go cannot read the second form.
pub(super) fn shortest(wanted: &[String], rest: &[String]) -> String {
    let length = |patterns: &[String]| patterns.iter().map(String::len).sum::<usize>();
    if length(wanted) > LONG && length(rest) < length(wanted) {
        return format!("^(?!({})$)", rest.join("|"));
    }
    any_of(wanted)
}
