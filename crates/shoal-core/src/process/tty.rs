//! Another process's terminal, and how it takes typed input.
use rustix::{
    fs::{Mode, OFlags},
    termios::{LocalModes, tcgetattr},
};
use std::path::{Path, PathBuf};

/// The terminal `pid` runs on, or `None` for a process without one or whose
/// records cannot be read.
pub(crate) fn of(pid: u32) -> Option<PathBuf> {
    super::identity::details::terminal(pid).ok().flatten()
}

/// Whether `tty` takes input a line at a time, as a terminal does until a
/// line editor reads it key by key; `None` when it cannot be read.
pub(crate) fn canonical(tty: &Path) -> Option<bool> {
    let flags = OFlags::RDONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = rustix::fs::open(tty, flags, Mode::empty()).ok()?;
    let settings = tcgetattr(file).ok()?;
    Some(settings.local_modes.contains(LocalModes::ICANON))
}

#[cfg(test)]
mod tests;
