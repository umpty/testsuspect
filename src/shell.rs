//! Writes a command so that it can be pasted into a shell.

/// Quotes the words for sh, bash, zsh and fish.
pub fn join<'a>(words: impl IntoIterator<Item = &'a str>) -> String {
    words.into_iter().map(quote).collect::<Vec<_>>().join(" ")
}

fn quote(word: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "_-./:=@%+,".contains(c);
    if !word.is_empty() && word.chars().all(is_plain) && !word.starts_with('=') {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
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
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn a_shell_reads_back_every_word(words in prop::collection::vec("[^\0]*", 0..4)) {
            let script = format!("printf '%s\\0' {}", join(words.iter().map(String::as_str)));
            let output = Command::new("sh").args(["-c", &script]).output().unwrap();
            let mut expected: Vec<u8> = words.join("\0").into_bytes();
            if words.is_empty() {
                expected = vec![0];
            } else {
                expected.push(0);
            }
            prop_assert_eq!(output.stdout, expected);
        }
    }
}
