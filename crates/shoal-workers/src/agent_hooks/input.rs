use std::{
    io::{IsTerminal, Read},
    os::fd::AsFd,
    time::Duration,
};

use crate::readiness::readable_within;

/// Hooks receive theirs before they start, while a caller that inherited an
/// open pipe or socket may never write or close it.
const EVENT_WAIT: Duration = Duration::from_secs(2);

/// A terminal, a silent input or another input reports none.
pub(super) fn event() -> Option<serde_json::Value> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() || !readable_within(stdin.as_fd(), EVENT_WAIT) {
        return None;
    }
    first_value(stdin.lock())
}

/// Reads the value without waiting for the input to close.
fn first_value(input: impl Read) -> Option<serde_json::Value> {
    serde_json::Deserializer::from_reader(input)
        .into_iter()
        .next()?
        .ok()
}

#[cfg(test)]
mod tests;
