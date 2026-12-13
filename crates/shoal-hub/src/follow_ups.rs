use crate::Hub;

#[must_use]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FollowUps {
    handovers: bool,
}

impl FollowUps {
    pub(crate) fn handovers() -> Self {
        Self { handovers: true }
    }

    pub(crate) fn and(self, later: Self) -> Self {
        Self {
            handovers: self.handovers || later.handovers,
        }
    }
}

impl Hub {
    pub(crate) fn follow_up(&self, follow_ups: FollowUps) {
        if follow_ups.handovers {
            self.handovers.changed();
        }
    }
}
