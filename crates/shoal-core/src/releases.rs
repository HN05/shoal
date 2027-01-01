//! Copies of Shoal's release that execution wrappers and the managed daemon run
//! from. macOS judges an access, such as to a removable volume, by the process
//! responsible for it, and denies it once the release that process runs is
//! gone, as when an update replaces the bundle or Homebrew removes the previous
//! version. Each therefore runs from a copy of its bundle under the state
//! directory, and holds a shared lock on the copy's `lock` file while it runs.
//! The lock sits beside the bundle, since a file added inside it breaks its
//! signature.
use std::{
    ffi::OsString,
    fs, io,
    os::fd::AsFd as _,
    path::{Path, PathBuf},
};

use crate::process::executable::Invoked;

mod inherited;
mod kept;
mod lease;
pub mod responsibility;
mod sweep;

pub use inherited::take as take_inherited;
use lease::Lease;

const LOCK: &str = "lock";
const TEMPORARY: &str = ".tmp-";

pub fn holds_locks() -> bool {
    inherited::locks().next().is_some()
}

pub struct Releases {
    root: PathBuf,
}

impl Releases {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

/// The installation that the daemon of a release copy's state directory was
/// started from, when `executable` runs from such a copy.
pub(crate) fn installation(executable: &Path) -> Option<PathBuf> {
    let copy = crate::fsutil::executables::app_bundle(executable)?.parent()?;
    let state = copy.parent()?.parent()?;
    let link = crate::executable_link::path(state);
    copy.join(LOCK).exists().then(|| fs::read_link(link).ok())?
}

pub struct Replacement {
    pub program: PathBuf,
    pub variables: Vec<(&'static str, OsString)>,
    /// Kept open until the replacement takes the lock over.
    _lease: Option<Lease>,
}

impl Replacement {
    /// Run a copy of the release whose main program is `executable`, started
    /// through `invoked`; `executable` itself, after a warning that names the
    /// failure, when the copy fails. A program outside a bundle keeps its
    /// grants by its path, which no upgrade removes, so it needs no copy.
    pub fn of(
        releases: Option<&Releases>,
        executable: PathBuf,
        invoked: &Invoked,
    ) -> io::Result<Self> {
        let lease = match releases.map(|releases| releases.lease(&executable)) {
            Some(Ok(lease)) => lease,
            Some(Err(error)) => {
                warn_uncopied(&executable, &error);
                None
            }
            None if lease::in_bundle(&executable) => {
                warn_uncopied(&executable, &"the state directory is unknown");
                None
            }
            None => None,
        };
        let locks: Vec<_> = inherited::locks()
            .chain(lease.iter().map(|lease| lease.lock.as_fd()))
            .collect();
        let variables = inherited::handover(invoked, &locks)?;
        Ok(Self {
            program: lease
                .as_ref()
                .map_or(executable, |lease| lease.executable.clone()),
            variables,
            _lease: lease,
        })
    }
}

fn warn_uncopied(executable: &std::path::Path, error: &dyn std::fmt::Display) {
    eprintln!(
        "warning: Shoal runs {} instead of a copy, so macOS denies its privacy access once that release is removed: {error}",
        executable.display()
    );
}

#[cfg(test)]
mod tests;
