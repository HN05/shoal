use std::{ffi::OsString, os::fd::RawFd, path::Path, process::Command};

mod cargo;

use cargo::runs_cargo;

const FIFO_IF_SUPPORTED: &str = "$(if $(if $(filter jobserver-fifo,$(.FEATURES)),$(if ";

const CARGO_FROM_MAKE: &str = " ,$(eval unexport CARGO_MAKEFLAGS))";

pub(super) fn environment(
    command: &Command,
    path: &Path,
    fd: RawFd,
    inherited: impl Fn(&str) -> Option<OsString>,
) -> [(&'static str, OsString); 3] {
    let (make, cargo) = job_options(command, path, fd);
    let merge = |variable: &str, options: &str| {
        let kept = inherited(variable);
        let flags = kept.as_deref().map(|value| value.to_string_lossy());
        OsString::from(with_jobserver(flags.as_deref(), options))
    };
    let gnu = gnu_make_flags(inherited("GNUMAKEFLAGS"), path, fd, &make);
    [
        ("MAKEFLAGS", merge("MAKEFLAGS", &make)),
        ("CARGO_MAKEFLAGS", merge("CARGO_MAKEFLAGS", &cargo)),
        ("GNUMAKEFLAGS", gnu),
    ]
}

const FORWARDED_FIFO: &str = "$(if $(filter jobserver-fifo,$(.FEATURES)),,\
                              $(if $(filter --jobserver-fds=fifo:";

// Cargo regenerates CARGO_MAKEFLAGS. The cmake crate copies that value
// to MAKEFLAGS. GNU make expands GNUMAKEFLAGS first.
fn gnu_make_flags(inherited: Option<OsString>, path: &Path, fd: RawFd, make: &str) -> OsString {
    let mut flags = inherited.unwrap_or_default();
    if let Some(value) = flags.to_str()
        && let Some((before, rest)) = value.split_once(FORWARDED_FIFO)
        && let Some((_, after)) = rest.split_once(")))")
    {
        flags = format!("{before}{after}").into();
    }
    if make.contains(FIFO_IF_SUPPORTED) {
        flags.push(format!(
            "{FORWARDED_FIFO}{},$(value MAKEFLAGS)),\
             $(eval MAKEFLAGS := $$(filter-out --jobserver-%, $$(MAKEFLAGS)) \
             --jobserver-fds={fd},{fd} --jobserver-auth={fd},{fd})))",
            path.display()
        ));
    }
    flags
}

fn job_options(command: &Command, path: &Path, fd: RawFd) -> (String, String) {
    // GCC 12 reads the first --jobserver-auth and expects descriptors.
    let descriptor = format!("-j --jobserver-fds={fd},{fd} --jobserver-auth={fd},{fd}");
    if runs_cargo(command) {
        return (descriptor.clone(), descriptor);
    }
    let Some(cargo) = fifo_flags(path) else {
        return (descriptor.clone(), descriptor);
    };
    // GNU make expands MAKEFLAGS before parsing it. Ninja reads the
    // whitespace-delimited --jobserver-auth option without expanding it.
    let make = if cargo.contains(['$', '(', ')', ',', '\\']) {
        descriptor
    } else {
        let inherited = descriptor_match(path, fd);
        format!(
            "{descriptor} {FIFO_IF_SUPPORTED}{inherited},,yes)), \
             --jobserver-auth=fifo:{}{CARGO_FROM_MAKE}",
            path.display()
        )
    };
    (make, cargo)
}

#[cfg(not(target_os = "macos"))]
fn descriptor_match(path: &Path, fd: RawFd) -> String {
    format!("$(filter {},$(realpath /dev/fd/{fd}))", path.display())
}

#[cfg(target_os = "macos")]
fn descriptor_match(path: &Path, fd: RawFd) -> String {
    use std::os::unix::fs::MetadataExt;

    let Ok(fifo) = path.metadata() else {
        return String::new();
    };
    // Darwin opens /dev/fd/N as a duplicate. With no file argument,
    // stat reports the object on standard input.
    format!(
        "$(filter {}:{},$(shell /usr/bin/stat -f %Ud:%Ui 2>/dev/null </dev/fd/{fd}))",
        fifo.dev(),
        fifo.ino()
    )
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
    let (_, after) = rest.split_once(CARGO_FROM_MAKE)?;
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
