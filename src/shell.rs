//! Writes a command so that it can be pasted into a shell.

/// Quotes the words for sh, bash, zsh and fish. A word with control characters is for
/// bash and zsh, because only they can write it without those characters.
pub fn join<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    words.into_iter().map(quote).collect::<Vec<_>>().join(" ")
}

fn quote(word: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "_-./:=@+,".contains(c);
    if !word.is_empty() && word.chars().all(is_plain) && !word.starts_with('=') {
        return word.to_owned();
    }
    if !word.contains(char::is_control) {
        return quote_for_all(word);
    }
    let mut quoted = String::from("$'");
    for c in word.chars() {
        match c {
            '\n' => quoted.push_str(r"\n"),
            '\\' | '\'' => quoted.extend(['\\', c]),
            c if c.is_control() => {
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    // Three octal digits, so that a digit that follows is not taken in.
                    quoted.extend(['\\', digit(byte >> 6), digit(byte >> 3), digit(byte)]);
                }
            }
            c => quoted.push(c),
        }
    }
    quoted.push('\'');
    quoted
}

/// Quotes a word without control characters. Between single quotes a backslash is one for
/// every shell, but fish takes it together with a quote or a backslash that follows, so
/// there it stands outside of the quotes.
fn quote_for_all(word: &str) -> String {
    let mut quoted = String::from("'");
    let mut rest = word.chars().peekable();
    while let Some(c) = rest.next() {
        let is_taken = matches!(rest.peek(), None | Some('\\' | '\''));
        match c {
            '\'' => quoted.push_str(r"'\''"),
            '\\' if is_taken => quoted.push_str(r"'\\'"),
            c => quoted.push(c),
        }
    }
    quoted.push('\'');
    quoted
}

fn digit(bits: u8) -> char {
    char::from(b'0' + (bits & 7))
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn leaves_plain_words_alone() {
        assert_eq!(
            join(["pytest", "a/b.py::test_c", "--x=1"]),
            "pytest a/b.py::test_c --x=1"
        );
        assert_eq!(
            join(["", "a b", "it's", "$x", "=ls"]),
            r"'' 'a b' 'it'\''s' '$x' '=ls'"
        );
        // fish reads \' and \\ between single quotes as one sign.
        assert_eq!(join([r"it\'; touch x"]), r"'it'\\''\''; touch x'");
        assert_eq!(join([r"a\.b\\c\"]), r"'a\.b'\\'\c'\\''");
        assert_eq!(join(["a\n\x1b1'\\"]), r"$'a\n\0331\'\\'");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn a_shell_reads_back_every_word(words in prop::collection::vec("([^\0]|[\\x01-\\x1f]|\\PC)*", 0..4)) {
            let script = format!("printf '%s\\0' {}", join(words.iter().map(String::as_str)));
            let output = Command::new("bash").args(["-c", &script]).output().unwrap();
            let mut expected: Vec<u8> = words.join("\0").into_bytes();
            if words.is_empty() {
                expected = vec![0];
            } else {
                expected.push(0);
            }
            prop_assert!(!script.contains(char::is_control));
            prop_assert_eq!(output.stdout, expected);
        }
    }
}
