//! Words of the shell commands a client shows for a person or an agent to
//! run.

/// `word` as a shell reads it back: as it is when it holds nothing a shell
/// treats specially, else in single quotes.
pub(crate) fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.,:/@%+=".contains(c);
    match !word.is_empty() && word.chars().all(plain) {
        true => word.to_owned(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    }
}
