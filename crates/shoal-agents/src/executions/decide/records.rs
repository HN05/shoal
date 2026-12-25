use shoal_ids::space_ids::SpaceNumber;

use crate::executions::StopRequest;
use crate::model::Protection;
use crate::restarts::steps::RestartState;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Records {
    pub stop: Option<StopRequest>,
    pub protection: Option<Protection>,
    pub restart: Option<RestartState>,
    pub saved: SavedStop,
    /// `None` when the daemon tracks no agent, else the stop asked of it that
    /// the store could not record, as on a full disk.
    pub tracked: Option<Option<StopRequest>>,
    pub shutting_down: bool,
    pub recovery_enabled: bool,
    pub space_number: Option<SpaceNumber>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SavedStop {
    #[default]
    None,
    Handoff,
    Paused,
}

impl SavedStop {
    pub fn holds_agent(self) -> bool {
        self != Self::None
    }
}

impl Records {
    pub fn stop_request(&self) -> Option<StopRequest> {
        let unrecorded = self.tracked.clone().flatten();
        self.stop.clone().or(unrecorded)
    }

    pub fn protection(&self) -> Option<Protection> {
        let unrecorded_stop = self.tracked.as_ref()?.is_some();
        let stopped = unrecorded_stop || self.stop.is_some();
        let protection = self.protection.clone();
        crate::control::stops::awaited(protection, stopped, self.restart.is_some())
    }

    pub fn restarting(&self) -> bool {
        matches!(
            self.restart,
            Some(RestartState::Begun | RestartState::Settled)
        )
    }
}
