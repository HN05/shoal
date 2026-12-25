use shoal_protocol::agent_ends::{EndCause, SessionEnd};
use shoal_protocol::executions::Restorer;

use crate::protocol::Control;

/// Unless a signal the daemon did not send ended the agent's session first, the
/// stop it sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    /// Also a restart. `recover` has the agent's wrapper restore it.
    Protection {
        recover: bool,
        cause: EndCause,
    },
    /// The agent waits for `shoal resume`. `cause` is `None` for a pause the
    /// daemon recorded no stop for.
    Pause {
        cause: Option<EndCause>,
    },
    Shutdown {
        cause: EndCause,
    },
    Ended {
        ending: Ending,
        oom_kills: u64,
    },
}

impl Halt {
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

    /// A signal that `ended` the session comes before the stop the daemon
    /// `sent`.
    pub fn reported(sent: Option<&Self>, ended: Option<Ending>, oom_kills: u64) -> Self {
        match (ended, sent) {
            (Some(ending), _) => Self::Ended { ending, oom_kills },
            (None, Some(sent)) => sent.clone(),
            (None, None) => Self::Pause { cause: None },
        }
    }

    fn cause(&self) -> Option<EndCause> {
        match self {
            Self::Protection { cause, .. } | Self::Shutdown { cause } => Some(cause.clone()),
            Self::Pause { cause } => cause.clone(),
            Self::Ended { ending, oom_kills } => Some(ending.cause(*oom_kills)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ending {
    pub end: SessionEnd,
    pub closed: bool,
}

impl Ending {
    pub fn cause(self, oom_kills: u64) -> EndCause {
        if self.closed {
            return EndCause::PlaceClosed;
        }
        EndCause::ended(self.end, oom_kills)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saving {
    pub cause: Option<EndCause>,
    pub restorer: Restorer,
}

#[derive(Debug, Clone, Copy)]
pub struct Paused {
    pub restores: bool,
    pub wrapper_known: bool,
}

/// A signal that ended the session, or a system shutdown, leaves the agent no
/// wrapper but needs no user either, so the agent queue restores it.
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
