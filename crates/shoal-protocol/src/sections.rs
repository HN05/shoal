use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::{Kind, LeaseKind, Section};

use crate::edits::Edit;
use crate::files::{AttachedFile, SentFile};
use crate::log::LogEntry;
use crate::model::{Checkpoint, CleanupReason, Completion, ConflictCheck, Execution};
use crate::processes::Leftover;
use crate::progress::{Progress, RecordedBlocker};
use crate::protocol::ErrorCode;
use crate::status_lines::StatusLine;
use crate::time::UnixTime;
use crate::transcripts::SpaceSessions;

pub use catalog::{Catalog, CatalogPart, OfferedPool, PortChoices};
pub use diffs::{DiffPage, FilePatch};
pub use leases::{
    Lease, LeaseRequest, LeasedContainers, Leases, MachineLeases, Services, SpaceLeases,
};
pub use space_fields::{Setup, SpaceFields, WorktreeFields};

mod catalog;
mod diffs;
mod entries;
mod leases;
mod space_fields;
mod space_status;
mod summaries;

/// What one section of an entity holds, as `view <entity>/<section>`
/// shows it.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "section")]
pub enum Content {
    Progress {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<Progress>,
    },
    Blockers {
        blockers: Vec<StepBlocker>,
    },
    Log {
        entries: Vec<LogEntry>,
    },
    Conflicts {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        check: Option<ConflictCheck>,
    },
    Edits {
        edits: Vec<Edit>,
    },
    Checkpoints {
        checkpoints: Vec<Checkpoint>,
    },
    Files {
        files: Vec<AttachedFile>,
    },
    AlertFiles {
        files: Vec<SentFile>,
    },
    Leases(Box<Leases>),
    Sessions(Box<Sessions>),
    Usage(Box<SpaceUsage>),
    Permissions {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permissions: Option<crate::config::permissions::Permissions>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Cleanup(Box<Cleanup>),
    /// A space's changes against its base, or a PR's, a page of files at a
    /// time.
    Diff(Box<DiffPage>),
    /// The edits made for a thread, with their lines.
    ThreadDiff {
        diffs: Vec<crate::edits::EditDiff>,
    },
    /// The code a thread's posts point at.
    Code {
        references: Vec<crate::code::CodeRef>,
    },
    /// Where the config files of a space, a repository or the machine
    /// lie, which `shoal config` reads the values of; a section shows no
    /// value, since a written one is a secret.
    Config {
        global: std::path::PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<std::path::PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<std::path::PathBuf>,
    },
    MachineUsage(Box<MachineUsage>),
    Queue {
        entries: Vec<crate::model::QueueEntry>,
    },
    MachineLeases(Box<MachineLeases>),
    Catalog(Box<Catalog>),
    /// The requests for clean simulators of a space, or of every space of
    /// a machine, newest first.
    History {
        requests: Vec<crate::sim::AuditEntry>,
    },
    Branches {
        branches: Vec<crate::branches::ListedBranch>,
    },
    Commits(crate::forge::activity::view::ListedCommits),
    Jobs {
        jobs: Vec<crate::forge::ci::run_view::RunJob>,
    },
    /// The log tails of a CI run's failed jobs.
    RunLog {
        logs: Vec<crate::forge::ci::checks::CheckLog>,
    },
    /// How long a CI run's jobs took, where the forge says.
    RunUsage {
        jobs: Vec<crate::forge::ci::run_view::RunJob>,
    },
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct MachineUsage {
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<crate::placement::snapshot::Capacity>,
}

/// A blocker of the space, or with its step's name, of one step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StepBlocker {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(flatten)]
    pub blocker: RecordedBlocker,
}

/// A space's agent, how it runs now, and the sessions its agents
/// reported.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct Sessions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    /// Its agent's turn, while the agent runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<crate::state::AgentState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cache_expires_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep: Option<crate::state::Sleep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake_at: Option<UnixTime>,
    /// Why its agent is asleep, while it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asleep: Option<crate::model::Asleep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<crate::model::AgentRestart>,
    /// The launch or restore of its agent while it waits in the queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<crate::model::QueueEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_retry: Option<crate::executions::TurnRetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_retry: Option<crate::executions::ProxyRetry>,
    pub sessions: SpaceSessions,
}

#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct SpaceUsage {
    /// The executions of its agents and commands.
    #[serde(default)]
    pub executions: Vec<Execution>,
    /// The processes its commands left running, of `leftover_count` in all.
    #[serde(default)]
    pub leftovers: Vec<Leftover>,
    #[serde(default)]
    pub leftover_count: usize,
    /// The latest turn whose usage its agents recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<crate::usage::Turn>,
    /// The CI jobs that run for its PRs and branch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jobs: Vec<RunningJob>,
    /// The CI jobs for its PRs and branch that wait to start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_jobs: Vec<crate::model::QueueEntry>,
}

/// A CI job that runs in a workspace of its own, by that workspace's name.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RunningJob {
    pub name: crate::space_names::SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<Box<crate::model::QueuedJob>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<crate::model::WorkspaceUsage>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Cleanup {
    pub reason: CleanupReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion: Option<Completion>,
    /// The PRs whose merge cleanup waits for, or the head a PR's
    /// merge was acknowledged at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_watch: Option<crate::links::pr::Registration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// An entity's status line, a line per relation that holds entities and a
/// line per section that has content.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Overview {
    pub line: StatusLine,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Box<SpaceFields>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<RelationSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SectionSummary>,
    /// Each failure that kept several sections unread, which `sections`
    /// leaves out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<UnreadSections>,
    /// Each source that listed only part of what the counts and the line
    /// read, so they may be short.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
}

/// How many entities of the kind `step` one step from the entity holds,
/// `noted` of which need attention, such as blocked spaces or unread
/// alerts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RelationSummary {
    pub step: Kind,
    pub total: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub noted: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SectionSummary {
    pub section: Section,
    pub summary: Summary,
}

/// What a section holds in a count or a line, as an overview shows it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Summary {
    /// How many items it holds, `noted` of which need attention.
    Count {
        count: usize,
        #[serde(default, skip_serializing_if = "is_zero")]
        noted: usize,
    },
    /// One line it holds, such as a status or a reason.
    Text { text: String },
    /// The latest entry of a log.
    Latest { entry: Box<LogEntry> },
    /// A section that could not be read, with why.
    Unread {
        #[schemars(with = "String")]
        code: ErrorCode,
        error: String,
    },
}

/// One failure that kept every section of `sections` unread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UnreadSections {
    pub sections: Vec<Section>,
    #[schemars(with = "String")]
    pub code: ErrorCode,
    pub error: String,
}

/// A space's own fields and its sections, as the machine that runs the
/// space reads them for another machine's overview.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SpaceSections {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Box<SpaceFields>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<SectionSummary>,
}

/// The section that holds the leases of the kind `only`, or of every kind.
fn lease_section(only: Option<LeaseKind>) -> Section {
    only.map_or(Section::Leases, LeaseKind::section)
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl Content {
    pub fn section(&self) -> Section {
        match self {
            Self::Progress { .. } => Section::Progress,
            Self::Blockers { .. } => Section::Blockers,
            Self::Log { .. } => Section::Log,
            Self::Conflicts { .. } => Section::Conflicts,
            Self::Edits { .. } => Section::Edits,
            Self::Checkpoints { .. } => Section::Checkpoints,
            Self::Files { .. } | Self::AlertFiles { .. } => Section::Files,
            Self::Leases(leases) => lease_section(leases.only),
            Self::Sessions(_) => Section::Sessions,
            Self::Usage(_) => Section::Usage,
            Self::Permissions { .. } => Section::Permissions,
            Self::Cleanup(_) => Section::Cleanup,
            Self::Diff(_) | Self::ThreadDiff { .. } => Section::Diff,
            Self::Code { .. } => Section::Code,
            Self::Config { .. } => Section::Config,
            Self::MachineUsage(_) | Self::RunUsage { .. } => Section::Usage,
            Self::Queue { .. } => Section::Queue,
            Self::MachineLeases(leases) => lease_section(leases.only),
            Self::Catalog(_) => Section::Catalog,
            Self::History { .. } => Section::History,
            Self::Branches { .. } => Section::Branches,
            Self::Commits(_) => Section::Commits,
            Self::Jobs { .. } => Section::Jobs,
            Self::RunLog { .. } => Section::Log,
        }
    }
}

#[cfg(test)]
mod tests;
