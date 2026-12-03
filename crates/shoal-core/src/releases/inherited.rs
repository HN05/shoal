//! What a wrapper hands the program it replaces itself with through the
//! environment: the path it was started through, which
//! [`crate::process::executable`] reads, and the descriptors of the release
//! locks it holds, which stay open across the replacement.
use std::{
    ffi::OsString,
    io,
    os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd, RawFd},
    sync::OnceLock,
};

use crate::{
    env::{self, Environment},
    fsutil::descriptors::set_inherited,
    process::executable::{self, Invoked},
};

static LOCKS: OnceLock<Vec<OwnedFd>> = OnceLock::new();

/// Keep what the process this one replaced handed it through `env`, the
/// environment this process inherited, and close its locks to the programs
/// this one starts.
///
/// # Safety
/// Call once, before anything else in this process owns a descriptor.
pub unsafe fn take(env: &Environment) {
    executable::take_inherited(env);
    let locks = (env.var(env::RELEASE_LOCKS).unwrap_or_default().split(':'))
        .filter_map(|fd| fd.parse().ok())
        .filter_map(adopt)
        .collect();
    let _ = LOCKS.set(locks);
}

/// The handed descriptor `fd`, closed to the programs this process starts;
/// none when it is not open.
fn adopt(fd: RawFd) -> Option<OwnedFd> {
    // SAFETY: the process this one replaced handed it the open descriptor,
    // which nothing else in this process owns.
    (fd > 2 && set_inherited(fd, false).is_ok()).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The descriptors of the release locks this process was handed.
pub(crate) fn locks() -> impl Iterator<Item = RawFd> {
    LOCKS.get().into_iter().flatten().map(OwnedFd::as_raw_fd)
}

/// The variables that hand `invoked` and `locks` to the program this process
/// replaces itself with, marking the locks to stay open across the
/// replacement.
pub(crate) fn handover(
    invoked: &Invoked,
    locks: &[RawFd],
) -> io::Result<Vec<(&'static str, OsString)>> {
    for &fd in locks {
        set_inherited(fd, true).map_err(io::Error::other)?;
    }
    let mut variables = invoked.handover()?;
    let locks: Vec<_> = locks.iter().map(ToString::to_string).collect();
    variables.push((env::RELEASE_LOCKS, locks.join(":").into()));
    Ok(variables)
}
