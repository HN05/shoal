#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedRestore {
    Unblocked,
    Alerted,
    Waiting,
}

impl BlockedRestore {
    pub fn decide(blocked: bool, waking_alert: bool) -> Self {
        match (blocked, waking_alert) {
            (false, _) => Self::Unblocked,
            (true, true) => Self::Alerted,
            (true, false) => Self::Waiting,
        }
    }

    pub fn due(self) -> bool {
        self != Self::Waiting
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockedStop {
    Unblocked,
    Stops,
    /// A restored agent reports itself idle before the first prompt delivers
    /// its alerts, and stopping it then would only restore it again.
    Answers,
    WaitsForUser,
}

impl BlockedStop {
    pub fn decide(blocked: bool, waking_alert: bool, user_waits: bool) -> Self {
        match (blocked, waking_alert, user_waits) {
            (false, _, _) => Self::Unblocked,
            (true, true, _) => Self::Answers,
            (true, false, true) => Self::WaitsForUser,
            (true, false, false) => Self::Stops,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StillBlocked {
    Resumed,
    Alerted,
}

#[cfg(test)]
mod tests;
