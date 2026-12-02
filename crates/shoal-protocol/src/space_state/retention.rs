//! The retention region: the claims the store records that keep a space
//! from unattended removal.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use super::{AgentRecords, AgentStage, SpaceSnapshot};
use crate::space_names::SpaceName;

/// A claim that keeps a space from unattended removal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "claim", rename_all = "snake_case")]
pub enum Claim {
    /// It is a task's, such as a waiting seed build's, and goes once its
    /// task ends.
    Task,
    Held,
    /// A thread it opened here waits for its holder.
    WaitingThread,
    /// A PR proposal waits for the user's approval.
    PrProposal,
    /// A push waits for the user's approval.
    PushRequest,
    /// A chat runs in its worktree.
    ChatRunning,
    /// A conversion waits to restart its agent in the new place.
    Converting,
    /// It looks for, or follows, the CI runs of a merge.
    MergeRuns,
    /// An agent launch in it waits in the queue or starts.
    QueuedAgent,
    /// An execution of its agent runs or has yet to reattach.
    AgentRunning,
    /// A stopped agent's record, its own or a chat's in its worktree,
    /// waits to restore.
    AgentSaved,
    /// A space above finished its assignment with cleanup, which takes
    /// this one too.
    AncestorCompleted {
        id: SpaceId,
        name: SpaceName,
    },
    /// Cleanup waits for the PRs it watches.
    PrWatch,
    Completed,
    Issue,
    /// It has no agent of its own, and the agent above it that does its
    /// work runs.
    CoordinatorRunning,
    RunningCommands,
    Permits,
    Simulators,
    /// Its containers may run.
    Containers,
}

impl Claim {
    /// The claims `snapshot` records, in the order cleanup checks them,
    /// with `agent`, the stage its agent records give.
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
            (claims.chat_running).then_some(Self::ChatRunning),
            (claims.converting).then_some(Self::Converting),
            (claims.merge_runs).then_some(Self::MergeRuns),
            (claims.queued_launch).then_some(Self::QueuedAgent),
            (!snapshot.agent.executions.is_empty()).then_some(Self::AgentRunning),
            (snapshot.agent.recovery || claims.chat_recovery).then_some(Self::AgentSaved),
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

/// Whether the agent of the nearest space `above` with one of its own runs.
fn coordinator_runs(above: &[AgentRecords]) -> bool {
    (above.iter())
        .map(AgentStage::of)
        .find(AgentStage::own)
        .is_some_and(|coordinator| coordinator.runs())
}

#[cfg(test)]
mod tests;
