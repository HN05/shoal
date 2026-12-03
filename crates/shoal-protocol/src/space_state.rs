//! A space's state by region, as `docs/design/states.md` describes it, and
//! its derivation from a snapshot of what the store records of the space.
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

/// A space's state: its presence, its own agent, its work and what keeps
/// it, as the store records them. What only a live check shows, such as a
/// worktree's files or the processes in its directory, stays outside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceState {
    pub presence: Presence,
    pub agent: AgentStage,
    pub work: Work,
    /// What keeps the space from unattended removal, in the order cleanup
    /// checks it.
    pub retention: Vec<Claim>,
}

impl SpaceState {
    /// The state `snapshot` records. Reads nothing else.
    pub fn of(snapshot: &SpaceSnapshot) -> Self {
        let agent = AgentStage::of(&snapshot.agent);
        Self {
            presence: Presence::of(snapshot),
            retention: Claim::of(snapshot, &agent),
            agent,
            work: Work::of(snapshot),
        }
    }

    /// What left its agent stopped, as the spec names it.
    pub fn stop_cause(&self) -> Option<StopCause> {
        match &self.agent {
            AgentStage::Stopped { cause } => {
                Some(StopCause::of(cause.as_ref(), self.work.done.is_some()))
            }
            _ => None,
        }
    }

    /// Whether its own agent, or a command Shoal tracks, runs in it.
    pub fn runs(&self) -> bool {
        self.agent.runs() || self.runs_commands()
    }

    /// Whether it [runs](Self::runs), or its agent sleeps until Shoal
    /// restores it, so that attaching or moving it reaches that agent.
    pub fn live(&self) -> bool {
        self.runs() || self.agent.asleep()
    }

    /// Whether a command Shoal tracks runs in it.
    pub fn runs_commands(&self) -> bool {
        self.retention.contains(&Claim::RunningCommands)
    }
}
