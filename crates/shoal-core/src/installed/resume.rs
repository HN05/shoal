//! Where a command continues once an update replaced Shoal while it ran:
//! the point it registered, else its own arguments while the daemon had
//! answered none of its requests that change state.
use std::{ffi::OsString, sync::Mutex};

use shoal_protocol::connection::ProtocolMismatch;

/// The arguments the installed release runs in place of this command, read
/// once it hands the command over.
type Arguments = Box<dyn FnOnce() -> Vec<OsString> + Send>;

static REGISTERED: Mutex<Option<Arguments>> = Mutex::new(None);

/// Continue this command with `arguments` after an update, in place of its
/// own. A command that goes on after a change registers them, and again as
/// it progresses.
pub fn resume_with(arguments: impl FnOnce() -> Vec<OsString> + Send + 'static) {
    *lock() = Some(Box::new(arguments));
}

fn lock() -> std::sync::MutexGuard<'static, Option<Arguments>> {
    REGISTERED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The arguments the installed release continues the command with: the
/// registered ones, else its own `arguments` while no answered request
/// `changed` state.
fn resume_point(
    registered: Option<Arguments>,
    changed: bool,
    arguments: impl FnOnce() -> Vec<OsString>,
) -> Option<Vec<OsString>> {
    match registered {
        Some(registered) => Some(registered()),
        None => (!changed).then(arguments),
    }
}

/// What becomes of a command that failed.
#[derive(Debug, PartialEq, Eq)]
enum HandOver {
    /// It fails with its error.
    Fail,
    /// The installed release continues it with these arguments.
    Continue(Vec<OsString>),
    /// It fails, telling the user to run it again with the update.
    RunAgain,
}

/// Only a daemon of another protocol, after an update replaced this binary,
/// hands a command over.
fn hand_over_plan(
    mismatch: bool,
    replaced: bool,
    point: impl FnOnce() -> Option<Vec<OsString>>,
) -> HandOver {
    if !(mismatch && replaced) {
        return HandOver::Fail;
    }
    match point() {
        Some(arguments) => HandOver::Continue(arguments),
        None => HandOver::RunAgain,
    }
}

/// Continue the command that failed with `error` from the installed release
/// when an update replaced Shoal while it ran, as its resume point says;
/// `changed` says whether the daemon answered one of its requests that
/// change state. Returns the error the command fails with otherwise, or
/// when the hand-over fails.
pub fn hand_over(error: anyhow::Error, changed: bool) -> anyhow::Error {
    let executable = super::started();
    let mismatch = error.is::<ProtocolMismatch>();
    let replaced = executable.installed().is_some();
    let point = || resume_point(lock().take(), changed, super::arguments::arguments);
    match hand_over_plan(mismatch, replaced, point) {
        HandOver::Fail => error,
        HandOver::Continue(arguments) => executable.take_over(|| arguments).unwrap_or(error),
        HandOver::RunAgain => anyhow::anyhow!(
            "Shoal was updated to a new version while this command ran; run it again"
        ),
    }
}

#[cfg(test)]
mod tests;
