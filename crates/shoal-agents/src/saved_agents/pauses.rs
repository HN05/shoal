//! What the daemon saves of an agent its wrapper paused: why it stopped and
//! what brings it back besides `shoal resume`.
use shoal_protocol::agent_ends::{EndCause, SessionEnd};
use shoal_protocol::executions::Restorer;

use crate::protocol::Control;

/// What stopped a paused agent: the stop the daemon sent, unless a signal
/// it did not send ended the agent's session first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    /// Memory, CPU or disk space protection, or a restart, which has the
    /// agent's wrapper restore it when `recover`.
    Protection { recover: bool, cause: EndCause },
    /// `shoal stop`, removal or another request that keeps the agent for
    /// `shoal resume`; none for a pause the daemon recorded no stop for.
    Pause { cause: Option<EndCause> },
    /// The system or the daemon shut down.
    Shutdown { cause: EndCause },
    /// A signal ended its session as `ending` says, after its scope counted
    /// `oom_kills`.
    Ended { ending: Ending, oom_kills: u64 },
}

impl Halt {
    /// The halt the stop `control` makes, none for a control that saves
    /// nothing.
    pub fn sent(control: &Control) -> Option<Self> {
        match control {
            Control::OverloadStop {
                recover,
                protection,
                ..
            } => Some(Self::Protection {
                recover: *recover,
                cause: protection.cause.clone(),
            }),
            Control::Pause {
                cause,
                shutdown: true,
                ..
            } => Some(Self::Shutdown {
                cause: cause.clone(),
            }),
            Control::Pause { cause, .. } => Some(Self::Pause {
                cause: Some(cause.clone()),
            }),
            _ => None,
        }
    }

    /// What paused the agent, as its wrapper reported that a signal `ended`
    /// its session after its scope counted `oom_kills`, or else as the
    /// daemon `sent` its stop. A pause the daemon recorded no stop for keeps
    /// it for `shoal resume`.
    pub fn reported(sent: Option<&Self>, ended: Option<Ending>, oom_kills: u64) -> Self {
        match (ended, sent) {
            (Some(ending), _) => Self::Ended { ending, oom_kills },
            (None, Some(sent)) => sent.clone(),
            (None, None) => Self::Pause { cause: None },
        }
    }

    /// Why the agent stopped, which its restore tells it.
    fn cause(&self) -> Option<EndCause> {
        match self {
            Self::Protection { cause, .. } | Self::Shutdown { cause } => Some(cause.clone()),
            Self::Pause { cause } => cause.clone(),
            Self::Ended { ending, oom_kills } => Some(ending.cause(*oom_kills)),
        }
    }
}

/// How a signal ended a paused agent's session, as its wrapper reported it:
/// `end`, a hangup of a place the user `closed` or a loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ending {
    pub end: SessionEnd,
    pub closed: bool,
}

impl Ending {
    /// Why the agent stopped, after its scope counted `oom_kills`.
    pub fn cause(self, oom_kills: u64) -> EndCause {
        if self.closed {
            return EndCause::PlaceClosed;
        }
        EndCause::ended(self.end, oom_kills)
    }
}

/// What the daemon saves of a paused agent: why it stopped and what brings
/// it back besides `shoal resume`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saving {
    pub cause: Option<EndCause>,
    pub restorer: Restorer,
}

/// The agent a halt paused, as its execution registered it.
#[derive(Debug, Clone, Copy)]
pub struct Paused {
    /// Its restore command restores it without the user.
    pub restores: bool,
    /// The daemon knows the wrapper that ran it, which can wait for it.
    pub wrapper_known: bool,
}

/// How to save the agent `halt` paused. Its wrapper restores it when
/// protection stopped it to restore it and the agent restores on its own.
/// The agent queue does when a signal ended its session or the system shut
/// down, which leaves it no wrapper but needs no user either, or when an agent
/// its wrapper cannot restore was put to sleep. Otherwise the user does.
pub fn decide(halt: &Halt, paused: Paused) -> Saving {
    let restorer = match halt {
        Halt::Protection { recover: true, .. } if paused.restores && paused.wrapper_known => {
            Restorer::Wrapper
        }
        Halt::Ended { ending, .. } if paused.restores && !ending.closed => Restorer::Queue,
        Halt::Shutdown { .. } if paused.restores => Restorer::Queue,
        // Shoal puts such an agent to sleep only for a launch to resume it.
        Halt::Protection {
            cause: EndCause::IdleSleep,
            ..
        } if !paused.restores => Restorer::Queue,
        _ => Restorer::User,
    };
    Saving {
        cause: halt.cause(),
        restorer,
    }
}

#[cfg(test)]
mod tests;
