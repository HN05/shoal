//! When Shoal stops an idle agent because its space is blocked, and when
//! that stop's restore is due. `docs/design/progress.md` says what
//! restores it.

/// What the restore of an agent stopped because its space was blocked
/// waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedRestore {
    /// Nothing blocks the space: the restore is due.
    Unblocked,
    /// The space is still blocked, but an alert that wakes the agent is
    /// unread: the restore is due, and the agent hears that it is still
    /// blocked.
    Alerted,
    /// The space is still blocked and no alert wakes the agent: the restore
    /// waits.
    Waiting,
}

impl BlockedRestore {
    /// The restore of an agent stopped in a space that is `blocked`, while
    /// a `waking_alert` is unread for it or not. Activity on the agent's own
    /// items is no alert, so it waits with the restore.
    pub fn decide(blocked: bool, waking_alert: bool) -> Self {
        match (blocked, waking_alert) {
            (false, _) => Self::Unblocked,
            (true, true) => Self::Alerted,
            (true, false) => Self::Waiting,
        }
    }

    /// Whether the restore is due.
    pub fn due(self) -> bool {
        self != Self::Waiting
    }
}

/// What an idle agent's blocked space makes of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedStop {
    /// Nothing blocks its space: it sleeps as any idle agent does.
    Unblocked,
    /// Its space is blocked and no alert that wakes it is unread: Shoal
    /// stops it.
    Stops,
    /// Its space is blocked, but an alert that wakes it is unread, which
    /// starts its next turn. A restored agent reports itself idle before
    /// the first prompt delivers its alerts, and stopping it then would
    /// only restore it again.
    Answers,
    /// Its space is blocked, but the user is engaged with it, such as by
    /// waking it to read it, and their wait has not passed: it keeps
    /// running for them.
    WaitsForUser,
}

impl BlockedStop {
    /// What an idle agent in a space that is `blocked` does, while a
    /// `waking_alert` is unread for it or not, Shoal's notices included,
    /// and while the wait of a user engaged with it runs or not.
    pub fn decide(blocked: bool, waking_alert: bool, user_waits: bool) -> Self {
        match (blocked, waking_alert, user_waits) {
            (false, _, _) => Self::Unblocked,
            (true, true, _) => Self::Answers,
            (true, false, true) => Self::WaitsForUser,
            (true, false, false) => Self::Stops,
        }
    }
}

/// Why an agent stopped because its space was blocked restores while the
/// space is still blocked, which decides what it is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StillBlocked {
    /// `shoal resume` restored it.
    Resumed,
    /// An alert that wakes it restored it, as [`BlockedRestore::Alerted`]
    /// says.
    Alerted,
}

#[cfg(test)]
mod tests;
