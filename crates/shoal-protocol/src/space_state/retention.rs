use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use super::{AgentRecords, AgentStage, SpaceSnapshot};
use crate::space_names::SpaceName;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "claim", rename_all = "snake_case")]
pub enum Claim {
    Task,
    Held,
    WaitingThread,
    PrProposal,
    PushRequest,
    Converting,
    MergeRuns,
    StackedBase,
    QueuedAgent,
    AgentRunning,
    AgentSaved,
    AncestorCompleted { id: SpaceId, name: SpaceName },
    PrWatch,
    Completed,
    Issue,
    CoordinatorRunning,
    RunningCommands,
    Permits,
    Simulators,
    Containers,
}

impl Claim {
    /// In the order cleanup checks the claims.
    pub(super) fn of(snapshot: &SpaceSnapshot, agent: &AgentStage) -> Vec<Self> {
        let claims = &snapshot.claims;
        let ancestor =
            (claims.completed_ancestor.clone()).map(|ancestor| Self::AncestorCompleted {
                id: ancestor.id,
                name: ancestor.name,
            });
        [
            (claims.task).then_some(Self::Task),
            (claims.held).then_some(Self::Held),
            (claims.waiting_thread).then_some(Self::WaitingThread),
            (claims.pr_proposal).then_some(Self::PrProposal),
            (claims.push_request).then_some(Self::PushRequest),
            (claims.converting).then_some(Self::Converting),
            (claims.merge_runs).then_some(Self::MergeRuns),
            (claims.stacked_base).then_some(Self::StackedBase),
            (claims.queued_launch).then_some(Self::QueuedAgent),
            (!snapshot.agent.executions.is_empty()).then_some(Self::AgentRunning),
            (snapshot.agent.recovery).then_some(Self::AgentSaved),
            ancestor,
            (claims.pr_watch).then_some(Self::PrWatch),
            (snapshot.completion.is_some()).then_some(Self::Completed),
            (claims.issue).then_some(Self::Issue),
            (!agent.own() && coordinator_runs(&claims.above)).then_some(Self::CoordinatorRunning),
            (claims.running_commands).then_some(Self::RunningCommands),
            (claims.leases.permits).then_some(Self::Permits),
            (claims.leases.simulators).then_some(Self::Simulators),
            (claims.leases.containers).then_some(Self::Containers),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

fn coordinator_runs(above: &[AgentRecords]) -> bool {
    (above.iter())
        .map(AgentStage::of)
        .find(AgentStage::own)
        .is_some_and(|coordinator| coordinator.runs())
}

#[cfg(test)]
mod tests;
