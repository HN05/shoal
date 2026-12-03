//! Shells: the text of the commands Shoal shows or hands to one, and the
//! programs that are one.

/// Shell text for `words`, quoting each word that is not plainly literal.
pub fn quote<S: AsRef<str>>(words: &[S]) -> String {
    words
        .iter()
        .map(|word| {
            let word = word.as_ref();
            let literal = !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "/._-+:=@%,".contains(c));
            if literal {
                word.to_owned()
            } else {
                format!("'{}'", word.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The programs Shoal takes for interactive shells, by name. A shell that
/// ran `exec` keeps its process but not its name.
const SHELLS: &[&str] = &[
    "sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "tcsh", "csh", "nu", "elvish", "xonsh",
];

/// Whether `name`, a program's name or path, names a shell. A login
/// shell's leading `-` is no part of the name.
pub(crate) fn is_shell(name: &str) -> bool {
    let name = name.rsplit('/').next().unwrap_or(name);
    SHELLS.contains(&name.trim_start_matches('-'))
}
