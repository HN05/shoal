use crate::space_names::SpaceName;
use crate::state::WorkspaceState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The variants go in the order the daemon checks them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum CleanupReason {
    NotReady {
        state: WorkspaceState,
    },
    Held,
    WaitingThread,
    PrProposal,
    PushRequest,
    QueuedAgent,
    AgentRunning,
    Converting,
    MergeRuns,
    StackedBase,
    Task,
    PrWatch,
    AncestorCompleted {
        workspace: SpaceName,
    },
    Completed {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        integrated: bool,
    },
    Issue,
    Recovering,
    AwaitsResume,
    RunningCommands,
    Permits,
    Simulators,
    Containers,
    ParentAgentRunning,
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
            Self::StackedBase => f.write_str("Worktrees stacked on one that would go with it"),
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
