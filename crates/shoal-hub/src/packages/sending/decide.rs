//! The decisions that move where sending a space's packages stands: each a
//! pure function of that standing and an event.
use std::time::Duration;

use super::states::{SendState, Sends};
use crate::time::UnixTime;

/// The least time between two packages of one space while its machine is
/// not at risk, and after a failed send whatever the risk, since each try
/// builds a whole package.
pub(super) const SEND_EVERY: Duration = Duration::from_secs(5 * 60);

/// Where sending a space's packages stands: its state, its record, and
/// whether a claim of this daemon run carries out a send of it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Standing {
    pub state: SendState,
    pub sends: Sends,
    pub claimed: bool,
}

impl Default for Standing {
    /// Where a space stands before anything was recorded of it.
    fn default() -> Self {
        Self {
            state: SendState::Current,
            sends: Sends::default(),
            claimed: false,
        }
    }
}

/// What happens to the sends of a space.
#[derive(Debug, Clone, Copy)]
pub(super) enum Event<'a> {
    /// A look at `now` found that a package of the space would hold
    /// `state`.
    Looked { state: &'a str, now: UnixTime },
    /// This machine begins to send a package at `now`, before its stream
    /// starts.
    Began { now: UnixTime },
    /// The hub kept the package, which holds `state`.
    Kept { state: &'a str },
    /// The send failed: the hub refused the package, or its build or the
    /// link failed.
    Failed,
    /// The hub keeps no package of the space, as once it dropped an
    /// `always_on` machine's, which this machine learned at `now`.
    Lacking { now: UnixTime },
}

/// What a look found a space needs.
#[derive(Debug, PartialEq)]
pub(super) enum Look {
    /// Nothing: the hub's package holds what it has.
    Current,
    /// Nothing yet: a send of it runs.
    Sending,
    /// A new package, which holds `state`.
    Send(String),
    /// A new package once `wait` passed.
    Wait(Duration),
}

/// Where `standing` moves on `event`. A send a claim no longer carries out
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

/// What a space that a look moved to `standing` needs at `now`, when the
/// package taken then would hold `state`. Its sends are `spaced`
/// [`SEND_EVERY`] apart or not, and after a failed send they always are.
pub(super) fn look(standing: &Standing, state: String, now: UnixTime, spaced: bool) -> Look {
    let spaced = match standing.state {
        SendState::Current => return Look::Current,
        SendState::Sending => return Look::Sending,
        SendState::Changed => spaced,
        SendState::Retrying => true,
    };
    match standing.sends.tried_at {
        Some(tried) if spaced && now.duration_since(tried) < SEND_EVERY => {
            Look::Wait(SEND_EVERY - now.duration_since(tried))
        }
        _ => Look::Send(state),
    }
}

/// When a look over spaces whose packages wait until `due` looks again,
/// once one of its sends `failed`: a failed send's retry is due
/// [`SEND_EVERY`] after it began, which is about now.
pub(super) fn retry_due(due: Option<Duration>, failed: bool) -> Option<Duration> {
    match failed {
        true => Some(due.map_or(SEND_EVERY, |due| due.min(SEND_EVERY))),
        false => due,
    }
}

impl Sends {
    /// These sends, with nothing the hub's package lacks.
    fn current(self) -> Self {
        Self {
            unsent_since: None,
            ..self
        }
    }

    /// These sends, with changes the hub's package lacks since `now`
    /// unless since earlier.
    fn changed_since(self, now: UnixTime) -> Self {
        Self {
            unsent_since: self.unsent_since.or(Some(now)),
            ..self
        }
    }
}

#[cfg(test)]
mod tests;
