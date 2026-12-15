use std::{ffi::OsString, os::fd::RawFd, path::Path};

const FIFO_IF_SUPPORTED: &str =
    "$(if $(filter jobserver-fifo,$(.FEATURES)), --jobserver-auth=fifo:";

pub(super) fn environment(
    path: &Path,
    fd: RawFd,
    inherited: impl Fn(&str) -> Option<OsString>,
) -> [(&'static str, OsString); 2] {
    let (make, cargo) = job_options(path, fd);
    [("MAKEFLAGS", make), ("CARGO_MAKEFLAGS", cargo)].map(|(variable, options)| {
        let kept = inherited(variable);
        let flags = kept.as_deref().map(|value| value.to_string_lossy());
        (variable, with_jobserver(flags.as_deref(), &options).into())
    })
}

fn job_options(path: &Path, fd: RawFd) -> (String, String) {
    let descriptor = format!("-j --jobserver-fds={fd},{fd}");
    let Some(cargo) = fifo_flags(path) else {
        let flags = format!("{descriptor} --jobserver-auth={fd},{fd}");
        return (flags.clone(), flags);
    };
    // GNU make expands MAKEFLAGS before parsing it. Ninja reads the
    // whitespace-delimited --jobserver-auth option without expanding it.
    let make = if cargo.contains(['$', '(', ')', ',', '\\']) {
        format!("{descriptor} --jobserver-auth={fd},{fd}")
    } else {
        format!("{descriptor} {FIFO_IF_SUPPORTED}{} )", path.display())
    };
    (make, cargo)
}

/// Make reads a first word without a dash as single-letter flags, such as
/// `n`, and variable assignments after `--`, whose values may hold
/// anything, so the jobserver's flags go after the first word and before
/// the assignments.
fn with_jobserver(inherited: Option<&str>, jobserver: &str) -> String {
    let inherited = inherited.unwrap_or_default();
    let (flags, assignments) = match inherited.find(" -- ") {
        Some(at) => inherited.split_at(at + 1),
        None if inherited.starts_with("-- ") => ("", inherited),
        None => (inherited, ""),
    };
    let cleaned = without_fifo_conditional(flags);
    let flags = cleaned.as_deref().unwrap_or(flags);
    let mut kept: Vec<&str> = (make_words(flags).into_iter())
        .filter(|word| !sets_jobs(word))
        .collect();
    kept.push(jobserver);
    kept.extend((!assignments.is_empty()).then_some(assignments));
    kept.join(" ")
}

fn without_fifo_conditional(flags: &str) -> Option<String> {
    let (before, rest) = flags.split_once(FIFO_IF_SUPPORTED)?;
    let (_, after) = rest.split_once(" )")?;
    Some(format!("{before}{after}"))
}

/// Make escapes whitespace within a word with a backslash.
fn make_words(flags: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let (mut start, mut escaped) = (None, false);
    for (at, character) in flags.char_indices() {
        match (character.is_whitespace() && !escaped, start) {
            (true, Some(from)) => {
                words.push(&flags[from..at]);
                start = None;
            }
            (true, None) => {}
            (false, None) => start = Some(at),
            (false, Some(_)) => {}
        }
        escaped = character == '\\' && !escaped;
    }
    words.extend(start.map(|from| &flags[from..]));
    words
}

fn sets_jobs(word: &str) -> bool {
    let numbered = |rest: &str| rest.is_empty() || rest.chars().all(|c| c.is_ascii_digit());
    word.strip_prefix("-j").is_some_and(numbered)
        || word == "--jobs"
        || word.starts_with("--jobs=")
        || word.starts_with("--jobserver-auth=")
        || word.starts_with("--jobserver-fds=")
}

/// The flags that name the fifo at `path` to a client that inherits no
/// descriptor on it, none where clients cannot read the path: they split
/// the flags at whitespace. Cargo, rustc, make 4.4 and ninja 1.13 read
/// them; make 4.3 fails on them.
pub fn fifo_flags(path: &Path) -> Option<String> {
    let path = path.to_str()?;
    let readable = !path.is_empty() && !path.contains(char::is_whitespace);
    readable.then(|| format!("-j --jobserver-auth=fifo:{path}"))
}

#[cfg(test)]
mod tests;
