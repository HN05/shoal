//! What follows a committed change of the hub's records, as values the
//! change's writer returns and [`Hub::follow_up`] runs after the commit.
//! See `docs/design/daemon.md#transactions`.
use crate::Hub;

/// The follow-ups of one or more changes of the hub's records.
#[must_use]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FollowUps {
    /// Wake the work that waits on the hand-overs.
    handovers: bool,
    /// Tell the machines that the pool changed.
    pool: bool,
}

impl FollowUps {
    /// Wake the work that waits on the hand-overs, as once one changed.
    pub(crate) fn handovers() -> Self {
        Self {
            handovers: true,
            pool: false,
        }
    }

    /// Tell the machines that the pool changed, as once a task left it.
    pub(crate) fn pool() -> Self {
        Self {
            handovers: false,
            pool: true,
        }
    }

    /// `self`'s follow-ups and `later`'s.
    pub(crate) fn and(self, later: Self) -> Self {
        Self {
            handovers: self.handovers || later.handovers,
            pool: self.pool || later.pool,
        }
    }
}

impl Hub {
    /// Run `follow_ups` once the change they follow committed, or at once
    /// for a wake that follows no change.
    pub(crate) fn follow_up(&self, follow_ups: FollowUps) {
        if follow_ups.handovers {
            self.handovers.changed();
        }
        if follow_ups.pool {
            self.pool_changed();
        }
    }
}
