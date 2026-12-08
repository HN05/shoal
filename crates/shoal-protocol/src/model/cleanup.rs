//! Why automatic cleanup keeps a space.
use crate::space_names::SpaceName;
use crate::state::WorkspaceState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The first condition that keeps a space from automatic cleanup, in the
/// order the daemon checks them, or the idle delay when none does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum CleanupReason {
    NotReady {
        state: WorkspaceState,
    },
    Held,
    /// A thread it opened waits for its holder.
    WaitingThread,
    /// A PR proposal waits for the user's approval.
    PrProposal,
    /// A push waits for the user's approval.
    PushRequest,
    /// An agent launch in the workspace waits in the agent queue or is starting.
    QueuedAgent,
    /// The space's agent runs.
    AgentRunning,
    /// The space was converted, and its agent restarts in the new place
    /// once its turn ends.
    Converting,
    /// The space looks for the default branch's CI runs for the merge
    /// commit of a PR it watched, or follows one that has not finished.
    MergeRuns,
    /// The space is a task's, which goes once its task ends.
    Task,
    PrWatch,
    /// An ancestor finished its assignment with cleanup, which takes this
    /// workspace too.
    AncestorCompleted {
        workspace: SpaceName,
    },
    Completed {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        integrated: bool,
    },
    Issue,
    /// The agent queue restores a stopped agent of the space.
    Recovering,
    /// A stopped agent or command of the space waits for `shoal resume`,
    /// since nothing restores it on its own.
    AwaitsResume,
    RunningCommands,
    Permits,
    Simulators,
    /// Its containers may run: its project is not stopped.
    Containers,
    /// No agent of its own works there, and the coordinator's agent, which
    /// does its work, runs.
    ParentAgentRunning,
    /// A space below it, here or on another machine, would go with it, so
    /// idle cleanup waits until the spaces below have gone on their own.
    SpacesBelow,
    MissingDirectory,
    Dirty,
    Unpushed {
        commits: u64,
    },
    DirectoryProcesses {
        processes: Vec<String>,
    },
    IdleDisabled,
    InspectionFailed {
        error: String,
    },
    /// Nothing keeps the workspace; idle cleanup removes it after this delay.
    Idle {
        minutes: u64,
    },
}

impl std::fmt::Display for CleanupReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotReady { state } => write!(f, "Workspace state: {state}"),
            Self::Held => f.write_str("Kept by holds"),
            Self::WaitingThread => f.write_str("Thread waiting for its holder"),
            Self::PrProposal => f.write_str("PR proposal waiting for approval"),
            Self::PushRequest => f.write_str("Push waiting for approval"),
            Self::QueuedAgent => f.write_str("Queued agent"),
            Self::AgentRunning => f.write_str("Agent running"),
            Self::Converting => f.write_str("Agent restarting after a conversion"),
            Self::MergeRuns => f.write_str("Waiting for CI runs of the merge"),
            Self::Task => f.write_str("Goes once its task ends"),
            Self::PrWatch => f.write_str("Waiting for watched PRs to merge"),
            Self::AncestorCompleted { workspace } => {
                write!(f, "{workspace} done; completion cleanup pending")
            }
            Self::Completed { integrated: false } => {
                f.write_str("Done; completion cleanup pending")
            }
            Self::Completed { integrated: true } => f.write_str("Done; integrated elsewhere"),
            Self::Issue => f.write_str("Assigned issue"),
            Self::Recovering => f.write_str("Execution recovery pending"),
            Self::AwaitsResume => f.write_str("Stopped work waits for shoal resume"),
            Self::RunningCommands => f.write_str("Tracked commands running"),
            Self::Permits => f.write_str("Resource permits held"),
            Self::Simulators => f.write_str("Simulator leases held"),
            Self::Containers => f.write_str("Containers not stopped"),
            Self::ParentAgentRunning => f.write_str("Parent agent running"),
            Self::SpacesBelow => f.write_str("Spaces below"),
            Self::MissingDirectory => f.write_str("Directory missing"),
            Self::Dirty => f.write_str("Uncommitted or untracked changes"),
            Self::Unpushed { commits } => write!(
                f,
                "{commits} {} neither pushed nor on the local default branch",
                if *commits == 1 { "commit" } else { "commits" }
            ),
            Self::DirectoryProcesses { processes } => {
                write!(f, "Processes using the directory: {}", processes.join(", "))
            }
            Self::IdleDisabled => f.write_str("Idle cleanup disabled"),
            Self::InspectionFailed { error } => write!(f, "Inspection failed: {error}"),
            Self::Idle { minutes } => write!(
                f,
                "Removed after {minutes} idle {}",
                if *minutes == 1 { "minute" } else { "minutes" }
            ),
        }
    }
}
