use crate::model::CleanupReason;
use crate::space_state::{Claim, SpaceState};

/// The rules that made a space a cleanup candidate, rechecked during removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Clean, unused, every commit pushed or merged, and no assignment state.
    Idle,
    /// Merged into the default branch and unused, whatever its assignment.
    Merged,
}

impl Rule {
    pub fn allows(self, check: &crate::removal::RemovalCheck) -> bool {
        match self {
            Rule::Idle => check.safe(),
            // Unsaved files go into the checkpoint. A base stays until PR
            // cleanup has moved the workspaces stacked on it.
            Rule::Merged => {
                check.unused()
                    && check.matches_default_branch
                    && check.workspace.stacked_worktrees.is_empty()
            }
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Rule::Idle => "idle, clean and fully pushed",
            Rule::Merged => "unused and merged",
        }
    }
}

/// Sweeps report it as a cleanup reason, and removal refuses with it at
/// every stage. A space that cannot have the item never has the
/// retention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retention {
    Held,
    /// A thread the space opened waits for its holder.
    WaitingThread,
    PrProposal,
    PushRequest,
    /// A launch in the agent queue or starting, or a restore once the daemon
    /// starts agents again.
    QueuedAgent,
    /// A conversion's agent restarts in or from the workspace once its turn
    /// ends.
    Converting,
    /// The space looks for the default branch's CI runs for a merge it
    /// watched, or follows one that has not finished.
    MergeRuns,
    /// Its PR watch has yet to move the worktrees stacked on one it would take
    /// along.
    StackedBase,
    /// The space is a task's, which goes once its task ends.
    Task,
}

pub fn completion_due(state: &SpaceState) -> bool {
    state.presence == crate::space_state::Presence::Ready
        && state.work.done.as_ref().is_some_and(|done| done.cleanup)
        && state.retention.iter().find_map(Retention::of).is_none()
}

pub fn require_unclaimed(state: &SpaceState) -> anyhow::Result<()> {
    if let Some(retention) = state.retention.iter().find_map(Retention::of) {
        anyhow::bail!("{retention}; retaining the space");
    }
    Ok(())
}

impl Retention {
    /// What `claim` keeps the space from, when it keeps it from every
    /// unattended removal.
    pub fn of(claim: &Claim) -> Option<Self> {
        match claim {
            Claim::Task => Some(Self::Task),
            Claim::Held => Some(Self::Held),
            Claim::WaitingThread => Some(Self::WaitingThread),
            Claim::PrProposal => Some(Self::PrProposal),
            Claim::PushRequest => Some(Self::PushRequest),
            Claim::Converting => Some(Self::Converting),
            Claim::MergeRuns => Some(Self::MergeRuns),
            Claim::StackedBase => Some(Self::StackedBase),
            Claim::QueuedAgent => Some(Self::QueuedAgent),
            Claim::AgentRunning
            | Claim::AgentSaved
            | Claim::AncestorCompleted { .. }
            | Claim::PrWatch
            | Claim::Completed
            | Claim::Issue
            | Claim::CoordinatorRunning
            | Claim::RunningCommands
            | Claim::Permits
            | Claim::Simulators
            | Claim::Containers => None,
        }
    }
}

impl From<Retention> for CleanupReason {
    fn from(retention: Retention) -> Self {
        match retention {
            Retention::Held => Self::Held,
            Retention::WaitingThread => Self::WaitingThread,
            Retention::PrProposal => Self::PrProposal,
            Retention::PushRequest => Self::PushRequest,
            Retention::QueuedAgent => Self::QueuedAgent,
            Retention::Converting => Self::Converting,
            Retention::MergeRuns => Self::MergeRuns,
            Retention::StackedBase => Self::StackedBase,
            Retention::Task => Self::Task,
        }
    }
}

/// Why removal refuses.
impl std::fmt::Display for Retention {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Held => "the space is held",
            Self::WaitingThread => "a thread it opened waits for its holder",
            Self::PrProposal => "a PR proposal waits for approval",
            Self::PushRequest => "a push waits for approval",
            Self::QueuedAgent => "its agent waits to start",
            Self::Converting => "its agent restarts after a conversion",
            Self::MergeRuns => "it waits for CI runs of its merge",
            Self::StackedBase => "worktrees are stacked on one that would go with it",
            Self::Task => "its task waits or runs",
        })
    }
}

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
        | Claim::Converting
        | Claim::MergeRuns
        | Claim::StackedBase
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
