//! What each claim of a space's retention means for cleanup by a rule.
use shoal_protocol::space_state::{Claim, SpaceState};

use super::super::Retention;
use crate::{cleanup::Rule, model::CleanupReason};

/// What a claim on a space means for its cleanup.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It keeps the space, for this reason.
    Keeps(CleanupReason),
    /// It keeps the space while a live check confirms it.
    Check(LiveCheck),
    /// The rule takes the space whatever it says.
    Ignored,
}

/// What a claim needs that only a live read tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveCheck {
    /// Its agent runs, besides the restores a removal stopped.
    AgentRuns,
    /// A saved agent waits to restore, besides the restores of idle agents,
    /// which their wrappers carry out, and those a removal stopped.
    AgentSaved,
    /// The completion of a space above still stands at that space's HEAD.
    AncestorCompleted,
    /// Its PR watch's record reads, so that one that does not fails the
    /// pass and reaches the user rather than keeping the space unseen.
    PrWatch,
}

/// What `claim`, a claim of `state`'s retention, means for cleanup by `rule`.
/// Merged cleanup takes a space whatever its saved agent, assignment and
/// coordinator say, since the default branch keeps its work.
pub fn verdict(claim: &Claim, rule: Rule, state: &SpaceState) -> Verdict {
    let idle_only = |verdict| match rule {
        Rule::Idle => verdict,
        Rule::Merged => Verdict::Ignored,
    };
    match claim {
        Claim::Task
        | Claim::Held
        | Claim::WaitingThread
        | Claim::PrProposal
        | Claim::PushRequest
        | Claim::ChatRunning
        | Claim::Converting
        | Claim::MergeRuns
        | Claim::QueuedAgent => Retention::of(claim).map_or(Verdict::Ignored, |retention| {
            Verdict::Keeps(retention.into())
        }),
        Claim::AgentRunning => Verdict::Check(LiveCheck::AgentRuns),
        Claim::AgentSaved => idle_only(Verdict::Check(LiveCheck::AgentSaved)),
        Claim::AncestorCompleted { .. } => idle_only(Verdict::Check(LiveCheck::AncestorCompleted)),
        Claim::PrWatch => idle_only(Verdict::Check(LiveCheck::PrWatch)),
        Claim::Completed => idle_only(Verdict::Keeps(CleanupReason::Completed {
            integrated: (state.work.done.as_ref()).is_some_and(|done| done.integrated),
        })),
        Claim::Issue => idle_only(Verdict::Keeps(CleanupReason::Issue)),
        Claim::CoordinatorRunning => idle_only(Verdict::Keeps(CleanupReason::ParentAgentRunning)),
        Claim::RunningCommands => Verdict::Keeps(CleanupReason::RunningCommands),
        Claim::Permits => Verdict::Keeps(CleanupReason::Permits),
        Claim::Simulators => Verdict::Keeps(CleanupReason::Simulators),
        Claim::Containers => Verdict::Keeps(CleanupReason::Containers),
    }
}

#[cfg(test)]
mod tests;
