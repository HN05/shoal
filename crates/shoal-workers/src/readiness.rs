//! Waiting a bounded time for a descriptor to have input.
use std::{
    os::fd::BorrowedFd,
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec},
    io::Errno,
};

/// The longest wait one `poll` takes: platforms without `ppoll` refuse a
/// timeout past `c_int::MAX` milliseconds.
const LONGEST_POLL: Duration = Duration::from_millis(i32::MAX as u64);

/// Whether `fd` has input or has reached its end within `wait`.
pub(crate) fn readable_within(fd: BorrowedFd<'_>, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let timeout =
            Timespec::try_from(left.min(LONGEST_POLL)).expect("the longest poll fits a timespec");
        match rustix::event::poll(&mut [PollFd::new(&fd, PollFlags::IN)], Some(&timeout)) {
            Err(Errno::INTR) => {}
            ready => return ready.is_ok_and(|ready| ready > 0),
        }
    }
}

#[cfg(test)]
mod tests;
