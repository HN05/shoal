use std::time::Duration;

use super::states::{SendState, Sends};
use crate::time::UnixTime;

/// Each try builds a whole package.
pub(super) const SEND_EVERY: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Standing {
    pub state: SendState,
    pub sends: Sends,
    pub claimed: bool,
}

impl Default for Standing {
    fn default() -> Self {
        Self {
            state: SendState::Current,
            sends: Sends::default(),
            claimed: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Event<'a> {
    Looked { state: &'a str, now: UnixTime },
    Began { now: UnixTime },
    Kept { state: &'a str },
    Failed,
    Lacking { now: UnixTime },
}

#[derive(Debug, PartialEq)]
pub(super) enum Look {
    Current,
    Sending,
    Send(String),
    Wait(Duration),
    /// The hub refuses a package of a space it does not list under this
    /// machine.
    Unlisted,
}

/// A send a claim no longer carries out
/// was cut off, as by a restart, so a look finds its space changed.
pub(super) fn decide(standing: &Standing, event: Event<'_>) -> Standing {
    let Standing {
        state,
        sends,
        claimed,
    } = standing.clone();
    let (state, sends) = match event {
        Event::Looked { .. } if state == SendState::Sending && claimed => (state, sends),
        Event::Looked { state: found, .. } if sends.sent.as_deref() == Some(found) => {
            (SendState::Current, sends.current())
        }
        Event::Looked { now, .. } => {
            let state = match state {
                SendState::Retrying => SendState::Retrying,
                _ => SendState::Changed,
            };
            (state, sends.changed_since(now))
        }
        Event::Began { now } => {
            let sends = Sends {
                tried_at: Some(now),
                ..sends.changed_since(now)
            };
            (SendState::Sending, sends)
        }
        Event::Kept { state: kept } => {
            let sends = Sends {
                sent: Some(kept.to_owned()),
                ..sends.current()
            };
            (SendState::Current, sends)
        }
        Event::Failed if state == SendState::Sending => (SendState::Retrying, sends),
        Event::Failed => (state, sends),
        Event::Lacking { now } => {
            let sends = Sends {
                sent: None,
                ..sends
            };
            match state {
                SendState::Current => (SendState::Changed, sends.changed_since(now)),
                state => (state, sends),
            }
        }
    };
    Standing {
        state,
        sends,
        claimed,
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Conditions {
    /// Whether a changed space waits `SEND_EVERY` after its last try.
    pub spaced: bool,
    pub listed: bool,
}

pub(super) fn look(standing: &Standing, state: String, now: UnixTime, at: Conditions) -> Look {
    let spaced = match standing.state {
        SendState::Current => return Look::Current,
        SendState::Sending => return Look::Sending,
        _ if !at.listed => return Look::Unlisted,
        SendState::Changed => at.spaced,
        SendState::Retrying => true,
    };
    match standing.sends.tried_at {
        Some(tried) if spaced && now.duration_since(tried) < SEND_EVERY => {
            Look::Wait(SEND_EVERY - now.duration_since(tried))
        }
        _ => Look::Send(state),
    }
}

pub(super) fn retry_due(due: Option<Duration>, failed: bool) -> Option<Duration> {
    match failed {
        true => Some(due.map_or(SEND_EVERY, |due| due.min(SEND_EVERY))),
        false => due,
    }
}

impl Sends {
    fn current(self) -> Self {
        Self {
            unsent_since: None,
            ..self
        }
    }

    fn changed_since(self, now: UnixTime) -> Self {
        Self {
            unsent_since: self.unsent_since.or(Some(now)),
            ..self
        }
    }
}

#[cfg(test)]
mod tests;
