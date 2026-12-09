use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod agent;
mod causes;
mod presence;
mod retention;
mod snapshot;
mod work;

pub use agent::{AgentStage, StartKind};
pub use causes::{SleepReason, StopCause};
pub use presence::Presence;
pub use retention::Claim;
pub use snapshot::{
    AgentRecords, ClaimRecords, CompletedAncestor, HeldLeases, PendingStart, SpaceSnapshot,
};
pub use work::{Done, Work};

/// What only a live check shows, such as a worktree's files or the processes
/// in its directory, stays outside the state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceState {
    pub presence: Presence,
    pub agent: AgentStage,
    pub work: Work,
    /// In the order cleanup checks the claims.
    pub retention: Vec<Claim>,
}

impl SpaceState {
    pub fn of(snapshot: &SpaceSnapshot) -> Self {
        let agent = AgentStage::of(&snapshot.agent);
        Self {
            presence: Presence::of(snapshot),
            retention: Claim::of(snapshot, &agent),
            agent,
            work: Work::of(snapshot),
        }
    }

    pub fn stop_cause(&self) -> Option<StopCause> {
        match &self.agent {
            AgentStage::Stopped { cause } => {
                Some(StopCause::of(cause.as_ref(), self.work.done.is_some()))
            }
            _ => None,
        }
    }

    pub fn runs(&self) -> bool {
        self.agent.runs() || self.runs_commands()
    }

    pub fn live(&self) -> bool {
        self.runs() || self.agent.asleep()
    }

    pub fn runs_commands(&self) -> bool {
        self.retention.contains(&Claim::RunningCommands)
    }
}
