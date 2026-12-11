//! What follows a committed reading of usage, as values its writers return
//! and [`crate::Meter`] runs after the commit. See
//! `docs/design/daemon.md#transactions`.
use crate::drift::Drift;

/// The follow-ups of a reading's write.
#[must_use]
#[derive(Debug, Default, PartialEq)]
pub(crate) struct FollowUps {
    /// Whether an alert to the user was recorded, which wakes those who
    /// follow the user's alerts.
    pub user_alerted: bool,
    /// The sessions found to gain assistant messages but no usage, which
    /// the daemon logs.
    pub unmetered: Vec<Drift>,
}
