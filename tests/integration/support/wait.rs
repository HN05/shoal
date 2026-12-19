use std::{thread, time::Duration};

use shoal_core::test_support::stalls::HangGuard;

pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    wait_for(what, || done().then_some(()));
}

pub fn wait_for<T>(what: &str, poll: impl FnMut() -> Option<T>) -> T {
    try_wait_for(poll).unwrap_or_else(|| panic!("timed out waiting for {what}"))
}

pub fn try_wait_for<T>(poll: impl FnMut() -> Option<T>) -> Option<T> {
    try_wait_within(super::HANG_GUARD, poll)
}

pub fn try_wait_within<T>(limit: Duration, mut poll: impl FnMut() -> Option<T>) -> Option<T> {
    let guard = HangGuard::start(limit);
    let mut pause = FIRST_PAUSE;
    loop {
        if let Some(value) = poll() {
            return Some(value);
        }
        if guard.expired() {
            return None;
        }
        thread::sleep(pause);
        pause = (pause * 3 / 2).min(LONGEST_PAUSE);
    }
}

const FIRST_PAUSE: Duration = Duration::from_millis(20);

/// The longest pause between polls. A poll often runs a Shoal command, so
/// a wait that lasts seconds polls a few times a second rather than fifty.
const LONGEST_PAUSE: Duration = Duration::from_millis(250);
