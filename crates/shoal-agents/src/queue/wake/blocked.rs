//! Whether the restore of an agent Shoal stopped because its space was
//! blocked is due. `docs/design/progress.md` says what restores it.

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
