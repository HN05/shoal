use std::{
    ffi::OsString,
    io,
    os::fd::{AsFd as _, AsRawFd as _, BorrowedFd, FromRawFd as _, OwnedFd, RawFd},
    sync::OnceLock,
};

use crate::{
    env::{self, Environment},
    fsutil::descriptors::set_inherited,
    process::executable::{self, Invoked},
};

static LOCKS: OnceLock<Vec<OwnedFd>> = OnceLock::new();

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

fn adopt(fd: RawFd) -> Option<OwnedFd> {
    // SAFETY: the process this one replaced handed it the descriptor, which
    // nothing else in this process owns. One that is not open fails the
    // first `fcntl` and is never owned, so nothing closes it.
    let borrowed = (fd > 2).then(|| unsafe { BorrowedFd::borrow_raw(fd) })?;
    set_inherited(borrowed, false).ok()?;
    // SAFETY: as above, and the descriptor is open.
    Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub(crate) fn locks<'a>() -> impl Iterator<Item = BorrowedFd<'a>> {
    let locks: &'a [OwnedFd] = LOCKS.get().map_or(&[], Vec::as_slice);
    locks.iter().map(OwnedFd::as_fd)
}

pub(crate) fn handover(
    invoked: &Invoked,
    locks: &[BorrowedFd<'_>],
) -> io::Result<Vec<(&'static str, OsString)>> {
    for &fd in locks {
        set_inherited(fd, true).map_err(io::Error::other)?;
    }
    let mut variables = invoked.handover()?;
    let locks: Vec<_> = locks.iter().map(|fd| fd.as_raw_fd().to_string()).collect();
    variables.push((env::RELEASE_LOCKS, locks.join(":").into()));
    Ok(variables)
}
