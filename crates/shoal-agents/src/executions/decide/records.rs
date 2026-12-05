//! What a decision reads of an execution as its event arrives: its records
//! in one transaction, and what the daemon keeps of it in memory.
use shoal_ids::space_ids::SpaceNumber;

use crate::executions::StopRequest;
use crate::model::Protection;
use crate::restarts::steps::RestartState;

/// What the store and the daemon hold of a connected execution.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Records {
    /// The stop request recorded beside it.
    pub stop: Option<StopRequest>,
    /// The protection stop recorded for its agent.
    pub protection: Option<Protection>,
    /// Where the restart under way of its agent stands.
    pub restart: Option<RestartState>,
    /// What its agent's record holds of a stop.
    pub saved: SavedStop,
    /// The daemon tracks its agent, with the stop asked of it that the
    /// store could not record, as on a full disk.
    pub tracked: Option<Option<StopRequest>>,
    /// The daemon shuts down.
    pub shutting_down: bool,
    /// The overload policy restores what load stopped.
    pub recovery_enabled: bool,
    /// The number of its space, while the space has one.
    pub space_number: Option<SpaceNumber>,
}

/// What an agent's record holds of a stop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SavedStop {
    /// No record of a stop.
    #[default]
    None,
    /// The agent as saved before a stop reached its wrapper, such as the
    /// handoff the daemon saves before its stop, which may never arrive.
    Handoff,
    /// The agent as its wrapper paused it for a stop that reached it.
    Paused,
}

impl SavedStop {
    /// Whether the record holds the agent, for its restore.
    pub fn holds_agent(self) -> bool {
        self != Self::None
    }
}

impl Records {
    /// The stop the daemon asked of it: the one recorded, else one its
    /// agent keeps since the store could not record it.
    pub fn stop_request(&self) -> Option<StopRequest> {
        let unrecorded = self.tracked.clone().flatten();
        self.stop.clone().or(unrecorded)
    }

    /// The protection stop whose restore its tracked agent awaits, as
    /// [`crate::control::stops::awaited`] says.
    pub fn protection(&self) -> Option<Protection> {
        let unrecorded_stop = self.tracked.as_ref()?.is_some();
        let stopped = unrecorded_stop || self.stop.is_some();
        let protection = self.protection.clone();
        crate::control::stops::awaited(protection, stopped, self.restart.is_some())
    }

    /// Whether a restart stops its agent, or stopped it and has not resumed
    /// it yet.
    pub fn restarting(&self) -> bool {
        matches!(
            self.restart,
            Some(RestartState::Begun | RestartState::Settled)
        )
    }
}
