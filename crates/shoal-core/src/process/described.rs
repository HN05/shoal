use std::{collections::HashMap, path::PathBuf};

use anyhow::Result;

use super::identity::{self, details};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    pub command: String,
    pub elapsed: u64,
}

pub fn describe(pids: &[u32]) -> Result<HashMap<u32, Description>> {
    let mut described = HashMap::new();
    for &pid in pids {
        if let Some(description) = description(pid)? {
            described.insert(pid, description);
        }
    }
    Ok(described)
}

/// `pid` as a person recognizes it, `None` once it has exited. One whose
/// arguments the kernel hides shows the file it runs.
fn description(pid: u32) -> Result<Option<Description>> {
    let Some(elapsed) = details::elapsed(pid)? else {
        return Ok(None);
    };
    let command = match details::arguments(pid) {
        Some(arguments) => command_line(&arguments),
        None => match identity::executable(pid) {
            Some(executable) => executable.to_string_lossy().into_owned(),
            None => return Ok(None),
        },
    };
    Ok(Some(Description {
        command: printable(&command),
        elapsed: elapsed.as_secs(),
    }))
}

/// The file `pid` runs, or its name where the kernel hides the file, for a
/// record that must not hold its arguments, which can carry secrets. `None`
/// once it has exited.
pub fn program(pid: u32) -> Option<String> {
    program_shown(identity::executable(pid), || name_without_file(pid))
}

fn program_shown(file: Option<PathBuf>, name: impl FnOnce() -> Option<String>) -> Option<String> {
    let program = file
        .map(|file| file.to_string_lossy().into_owned())
        .or_else(name)?;
    Some(printable(&program))
}

/// Linux hides the file of root's processes and of the user's own systemd.
/// The name is a best effort: a process can set its own, and the kernel cuts
/// it to 15 bytes.
#[cfg(target_os = "linux")]
fn name_without_file(pid: u32) -> Option<String> {
    super::directories::name(pid).ok().flatten()
}

/// macOS shows the file of every process.
#[cfg(target_os = "macos")]
fn name_without_file(_pid: u32) -> Option<String> {
    None
}

fn command_line(arguments: &[std::ffi::OsString]) -> String {
    arguments
        .iter()
        .map(|argument| argument.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` with each control character shown as `?`, as `ps` shows it, so a
/// newline or escape sequence in an argument cannot change the terminal or
/// split a listing.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

#[cfg(test)]
mod tests;
