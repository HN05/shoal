use crate::Hub;

#[must_use]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FollowUps {
    handovers: bool,
    /// Tell the machines that the pool changed.
    pool: bool,
}

impl FollowUps {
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

    pub(crate) fn and(self, later: Self) -> Self {
        Self {
            handovers: self.handovers || later.handovers,
            pool: self.pool || later.pool,
        }
    }
}

impl Hub {
    pub(crate) fn follow_up(&self, follow_ups: FollowUps) {
        if follow_ups.handovers {
            self.handovers.changed();
        }
        if follow_ups.pool {
            self.pool_changed();
        }
    }
}
