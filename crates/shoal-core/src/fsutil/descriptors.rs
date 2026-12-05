//! File descriptors this process hands to the programs it execs.
use std::os::fd::{AsFd, AsRawFd as _};

use anyhow::{Context as _, Result};
use rustix::io::{FdFlags, fcntl_getfd, fcntl_setfd};

/// Set whether descriptor `fd` stays open in a program this process execs.
pub fn set_inherited(fd: impl AsFd, inherited: bool) -> Result<()> {
    let fd = fd.as_fd();
    let number = fd.as_raw_fd();
    let flags = fcntl_getfd(fd).with_context(|| format!("inspect descriptor {number}"))?;
    let flags = if inherited {
        flags - FdFlags::CLOEXEC
    } else {
        flags | FdFlags::CLOEXEC
    };
    fcntl_setfd(fd, flags).with_context(|| format!("configure descriptor {number}"))
}
