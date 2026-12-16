use super::{
    QueuedJob, Space, SpaceLinks, SpaceRepository, Workdir, WorktreeRef, Writer, WrittenWorktree,
};
use crate::space_names::SpaceName;
use crate::space_state::{SpaceSnapshot, SpaceState};
use crate::state::WorkspaceState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_refs::{BranchName, CommitId};
use shoal_selectors::Selector;
use std::path::{Path, PathBuf};

pub type Workspace = Space<SpaceRepository<Worktree>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Worktree {
    #[serde(rename = "worktree_id")]
    pub id: WorktreeId,
    #[serde(rename = "worktree_number", default)]
    pub number: WorktreeNumber,
    pub path: PathBuf,
    #[serde(flatten)]
    pub head: Head,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_from: Option<CopiedFrom>,
    pub state: WorkspaceState,
    pub error: Option<String>,
    pub checkout: Checkout,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_review: Option<crate::reviews::ReviewStatus>,
    #[serde(default)]
    pub setup_skipped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparation_waits: Option<PreparationWait>,
    /// The worktree whose branch this one builds on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_worktree: Option<WrittenWorktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builds_on: Option<crate::forge::numbers::PullNumber>,
    /// The worktrees that build on this one's branch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stacked_worktrees: Vec<WrittenWorktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<WorkspaceUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<Box<QueuedJob>>,
}

impl Worktree {
    /// The space that commands about the worktree this one builds on act
    /// through, while it builds on one.
    pub fn base_writer(&self) -> Option<&Writer> {
        self.base_worktree.as_ref()?.writer()
    }

    /// For each worktree built on this one, the space that commands about
    /// it act through.
    pub fn stacked_writers(&self) -> impl Iterator<Item = &Writer> {
        self.stacked_worktrees
            .iter()
            .filter_map(WrittenWorktree::writer)
    }

    /// The reference other records give to it.
    pub fn reference(&self) -> WorktreeRef {
        WorktreeRef {
            id: self.id.clone(),
            number: self.number,
            path: self.path.clone(),
            branch: self.branch().cloned(),
        }
    }

    /// Its worktree directory's name, the last part of its path, which
    /// `{workspace}` and its terminal session take since it never changes.
    pub fn directory_name(&self) -> &str {
        directory_name(&self.path)
    }

    pub fn branch(&self) -> Option<&BranchName> {
        self.head.branch()
    }

    pub fn at(&self) -> Option<&StartingCommit> {
        self.head.at()
    }

    pub fn waits_for_blockers(&self) -> bool {
        matches!(
            self.preparation_waits,
            Some(PreparationWait::Blockers { .. })
        )
    }

    pub fn preparation_hold(&self, runs: bool) -> Option<PreparationHold<'_>> {
        match (self.state, &self.preparation_waits) {
            (WorkspaceState::Failed, _) => Some(PreparationHold::Failed),
            (WorkspaceState::Preparing, Some(waits)) => Some(PreparationHold::Waits(waits)),
            // A setup the daemon refused never started.
            (WorkspaceState::Preparing, None) if !runs => Some(PreparationHold::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreparationHold<'a> {
    Failed,
    Waits(&'a PreparationWait),
}

impl PreparationHold<'_> {
    pub fn refusal(self, name: &SpaceName, number: SpaceNumber) -> String {
        let number = Selector::from(number);
        match self {
            Self::Failed => {
                format!("the setup of {name} failed; retry it with `shoal setup {number}`")
            }
            Self::Waits(PreparationWait::Stopped) => {
                format!("the setup of {name} was stopped; start it with `shoal setup {number}`")
            }
            Self::Waits(waits @ PreparationWait::Blockers { .. }) => {
                format!("{name} is blocked by {waits}, and its preparation starts once that clears")
            }
            Self::Waits(waits) => {
                format!("the preparation of {name} waits for {waits} and starts once that clears")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Checkout {
    /// Its preparation still creates the worktree, from the plan its record
    /// keeps; what an earlier try recorded before it failed or was cut
    /// short.
    Pending {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<Base>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        git_dir: Option<PathBuf>,
    },
    Created {
        base: Base,
        /// Git's per-worktree admin directory, whose owner marker verifies
        /// the worktree was not moved or replaced.
        git_dir: PathBuf,
    },
}

impl Checkout {
    pub const UNRECORDED: Self = Self::Pending {
        base: None,
        git_dir: None,
    };

    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Pending { .. })
    }

    pub fn unborn(&self) -> bool {
        matches!(self, Self::Pending { git_dir: None, .. })
    }

    pub fn base(&self) -> Option<&Base> {
        match self {
            Self::Pending { base, .. } => base.as_ref(),
            Self::Created { base, .. } => Some(base),
        }
    }

    pub fn base_ref(&self) -> Option<&str> {
        self.base()?.reference.as_deref()
    }

    pub fn git_dir(&self) -> Option<&Path> {
        match self {
            Self::Pending { git_dir, .. } => git_dir.as_deref(),
            Self::Created { git_dir, .. } => Some(git_dir),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Base {
    pub commit: CommitId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "for", rename_all = "snake_case")]
pub enum PreparationWait {
    Blockers {
        blocked_by: Vec<String>,
    },
    Base {
        space: String,
    },
    /// The preparation of the workspace it copies.
    Copy {
        space: String,
    },
    Disk,
    Stopped,
}

impl std::fmt::Display for PreparationWait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Blockers { blocked_by } => f.write_str(&blocked_by.join(", ")),
            Self::Base { space } => write!(f, "the branch of {space}"),
            Self::Copy { space } => write!(f, "the preparation of {space}"),
            Self::Disk => f.write_str("disk space"),
            Self::Stopped => f.write_str("`shoal setup`"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Head {
    Branch(BranchName),
    #[serde(rename = "at")]
    Commit(StartingCommit),
}

impl Head {
    pub fn branch(&self) -> Option<&BranchName> {
        match self {
            Self::Branch(branch) => Some(branch),
            Self::Commit(_) => None,
        }
    }

    pub fn at(&self) -> Option<&StartingCommit> {
        match self {
            Self::Branch(_) => None,
            Self::Commit(at) => Some(at),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceUsage {
    /// Percent of one core used since the previous sample; absent until the
    /// daemon has two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<f64>,
    pub memory_bytes: u64,
    /// What of `memory_bytes` the space's commands hold, such as its
    /// `shoal run` commands and demos, with what they started.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub command_memory_bytes: u64,
    pub processes: usize,
}

impl WorkspaceUsage {
    pub fn agent_memory_bytes(&self) -> u64 {
        self.memory_bytes.saturating_sub(self.command_memory_bytes)
    }
}

fn is_zero(bytes: &u64) -> bool {
    *bytes == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StartingCommit {
    pub commit: CommitId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_for: Option<MadeFor>,
}

impl StartingCommit {
    /// What a directory for a workspace started here is named after,
    /// whatever the workspace's name: the ref it was made for with the
    /// short commit, such as `main-84d4405`, a PR's number, such as `pr-7`,
    /// or the short commit alone.
    pub fn directory_seed(&self) -> String {
        let short = self.commit.abbreviated(7);
        match &self.made_for {
            Some(MadeFor::Ref(reference)) => format!("{reference}-{short}"),
            Some(MadeFor::Pr(number)) => format!("pr-{number}"),
            None => short.to_owned(),
        }
    }

    pub fn label(&self) -> String {
        let short = self.commit.abbreviated(7);
        match &self.made_for {
            Some(made_for) => format!("{short} ({made_for})"),
            None => short.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CopiedFrom {
    pub workspace: Option<WorkspaceRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<CheckpointNumber>,
    pub starting_checkpoint: CheckpointNumber,
    /// That checkpoint's HEAD, and the commit that keeps its files.
    pub head: CommitId,
    pub commit: CommitId,
    /// The tree of the index it started with, which the checkpoint does not
    /// keep.
    #[serde(default)]
    pub index: String,
}

impl CopiedFrom {
    pub fn took_files(&self) -> bool {
        self.checkpoint.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MadeFor {
    Ref(String),
    Pr(crate::forge::numbers::PullNumber),
}

impl std::fmt::Display for MadeFor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ref(name) => f.write_str(name),
            Self::Pr(number) => write!(f, "{}", number.selector()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceRef {
    pub id: SpaceId,
    pub name: SpaceName,
    pub branch: Option<BranchName>,
}

impl Workspace {
    /// The PR its branch builds on, while that PR is assigned, as `shoal
    /// branch create --head` leaves it. Whether the branch pushes to that
    /// PR's head is Git's to say.
    pub fn assigned_base_pull(&self) -> Option<crate::forge::numbers::PullNumber> {
        let number = self.builds_on?;
        let assigned = (self.links.prs.iter()).any(|pr| pr.url.pull().ok() == Some(number));
        assigned.then_some(number)
    }

    pub fn repository_id(&self) -> &RepositoryId {
        &self.repository.id
    }

    pub fn new_record(
        repository_id: RepositoryId,
        name: SpaceName,
        path: PathBuf,
        head: Head,
        state: WorkspaceState,
    ) -> Self {
        Self::record(SpaceId::generate(), repository_id, name, path, head, state)
    }

    pub fn record(
        id: SpaceId,
        repository_id: RepositoryId,
        name: SpaceName,
        path: PathBuf,
        head: Head,
        state: WorkspaceState,
    ) -> Self {
        let worktree = Worktree {
            id: WorktreeId::generate(),
            number: WorktreeNumber::default(),
            path,
            head,
            copied_from: None,
            state,
            error: None,
            checkout: Checkout::UNRECORDED,
            latest_review: None,
            setup_skipped: false,
            preparation_waits: None,
            base_worktree: None,
            builds_on: None,
            stacked_worktrees: Vec::new(),
            usage: None,
            job: None,
        };
        Self {
            id,
            number: SpaceNumber::default(),
            name,
            mode: None,
            narrowing: Default::default(),
            links: SpaceLinks::default(),
            review: Vec::new(),
            holds: Vec::new(),
            agent_state: None,
            progress: None,
            sleep: None,
            wake_at: None,
            asleep: None,
            restart: None,
            labels: Default::default(),
            coordinator_state: None,
            agent: None,
            completion: None,
            disposable: false,
            hidden: false,
            instead: Default::default(),
            started_at: crate::time::UnixTime::now(),
            tmp_dir: None,
            parent: None,
            children: Vec::new(),
            accesses: Vec::new(),
            workdir: Workdir::Worktree(worktree.reference()),
            space_state: SpaceState::of(&SpaceSnapshot::workspace(state)),
            repository: SpaceRepository {
                id: repository_id,
                worktree,
            },
        }
    }

    /// Name its worktree, where its agent works, `id` and `number`.
    pub fn identify_worktree(&mut self, id: WorktreeId, number: WorktreeNumber) {
        self.repository.worktree.id = id;
        self.repository.worktree.number = number;
        self.workdir = Workdir::Worktree(self.repository.worktree.reference());
    }

    pub fn reference(&self) -> WorkspaceRef {
        WorkspaceRef {
            id: self.id.clone(),
            name: self.name.clone(),
            branch: self.branch().cloned(),
        }
    }

    pub fn require_branch(&self, action: &str) -> anyhow::Result<&BranchName> {
        match &self.head {
            Head::Branch(branch) => Ok(branch),
            Head::Commit(_) => Err(no_branch(&self.name, action)),
        }
    }

    pub fn branch_or_name(&self) -> &str {
        match &self.head {
            Head::Branch(branch) => branch.as_str(),
            Head::Commit(_) => &self.name,
        }
    }

    /// `path` is canonical.
    pub fn contains(&self, path: &Path) -> bool {
        std::fs::canonicalize(&self.path).is_ok_and(|root| path.starts_with(root))
    }

    pub fn innermost<'a>(workspaces: &'a [Workspace], path: &Path) -> Option<&'a Workspace> {
        workspaces
            .iter()
            .filter(|w| w.contains(path))
            .max_by_key(|w| w.path.components().count())
    }
}

pub fn no_branch(name: &str, action: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "workspace {name} is at a commit and has no branch; {action} needs a branch, which shoal branch create gives it"
    )
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct OpenedWorkspace {
    pub workspace: Workspace,
    pub reused: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Refreshed {
    pub workspace: Workspace,
    pub target: String,
    pub from: CommitId,
    pub to: CommitId,
    pub up_to_date: bool,
    pub setup: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Branch {
    pub name: BranchName,
    pub remote: Option<String>,
}

pub(super) fn directory_name(path: &Path) -> &str {
    (path.file_name())
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
