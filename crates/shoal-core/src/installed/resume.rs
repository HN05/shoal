use std::{ffi::OsString, sync::Mutex};

use shoal_protocol::connection::ProtocolMismatch;

type Arguments = Box<dyn FnOnce() -> Vec<OsString> + Send>;

static REGISTERED: Mutex<Option<Arguments>> = Mutex::new(None);

pub fn resume_with(arguments: impl FnOnce() -> Vec<OsString> + Send + 'static) {
    *lock() = Some(Box::new(arguments));
}

/// Drop the arguments [`resume_with`] registered, which no longer name
/// what the command does.
pub fn forget_resume() {
    *lock() = None;
}

fn lock() -> std::sync::MutexGuard<'static, Option<Arguments>> {
    REGISTERED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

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

#[derive(Debug, PartialEq, Eq)]
enum HandOver {
    Fail,
    Continue(Vec<OsString>),
    RunAgain,
}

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
