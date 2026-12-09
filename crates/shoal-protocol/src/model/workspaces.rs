//! Workspace records and the commit, copy or branch they start from.
use super::{QueuedJob, Space, SpaceLinks, SpaceRepository, Workdir};
use crate::space_names::SpaceName;
use crate::space_state::{SpaceSnapshot, SpaceState};
use crate::state::WorkspaceState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_refs::{BranchName, CommitId};
use shoal_selectors::Selector;
use std::path::{Path, PathBuf};

/// A workspace: a space with a worktree of its own in its repository.
pub type Workspace = Space<SpaceRepository<Worktree>>;

/// What only a workspace has: the worktree it owns, with its branch and how
/// it was made and set up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Worktree {
    pub path: PathBuf,
    #[serde(flatten)]
    pub head: Head,
    /// What a copy of another workspace started from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_from: Option<CopiedFrom>,
    pub state: WorkspaceState,
    pub error: Option<String>,
    /// Whether Git created its worktree, with what its creation recorded.
    pub checkout: Checkout,
    /// Its newest local review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_review: Option<crate::reviews::ReviewStatus>,
    /// Whether it was created without setup, which `shoal setup` runs.
    #[serde(default)]
    pub setup_skipped: bool,
    /// What its preparation waits for before it creates the worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preparation_waits: Option<PreparationWait>,
    /// The workspace whose branch this one's branch builds on.
    #[serde(default)]
    pub base_workspace: Option<WorkspaceRef>,
    /// The fork's PR at whose head its branch was created, which a PR from
    /// the branch builds on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builds_on: Option<crate::forge::numbers::PullNumber>,
    /// Workspaces that record this one as their base.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stacked_workspaces: Vec<WorkspaceRef>,
    /// What its processes use, while any run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<WorkspaceUsage>,
    /// The CI job the runner runs here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<Box<QueuedJob>>,
}

impl Worktree {
    /// Its worktree directory's name, the last part of its path, which
    /// `{workspace}` and its terminal session take since it never changes.
    pub fn directory_name(&self) -> &str {
        directory_name(&self.path)
    }

    /// Its branch; `None` for a workspace at a commit.
    pub fn branch(&self) -> Option<&BranchName> {
        self.head.branch()
    }

    /// The commit it was created at; `None` for a workspace on a branch.
    pub fn at(&self) -> Option<&StartingCommit> {
        self.head.at()
    }

    /// Whether its preparation waits for the blockers of the agent that
    /// opens it.
    pub fn waits_for_blockers(&self) -> bool {
        matches!(
            self.preparation_waits,
            Some(PreparationWait::Blockers { .. })
        )
    }

    /// What keeps its agent from starting until its preparation goes on,
    /// given whether an execution `runs` in it, as when its setup runs.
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

/// What keeps a workspace's agent from starting until its preparation goes
/// on, which a resume or attach of it refuses with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreparationHold<'a> {
    /// Its setup failed or never started, and `shoal setup` retries it.
    Failed,
    Waits(&'a PreparationWait),
}

impl PreparationHold<'_> {
    /// Why the agent of the workspace `name`, numbered `number`, cannot
    /// start yet, naming what moves it on.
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

/// Whether Git created a workspace's worktree, with what its creation
/// recorded.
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
    /// Git created it.
    Created {
        base: Base,
        /// Git's per-worktree admin directory, whose owner marker verifies
        /// the worktree was not moved or replaced.
        git_dir: PathBuf,
    },
}

impl Checkout {
    /// A worktree still to be created, of which nothing is recorded yet.
    pub const UNRECORDED: Self = Self::Pending {
        base: None,
        git_dir: None,
    };

    /// Whether its worktree is still to be created, which its preparation
    /// does before its setup.
    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Pending { .. })
    }

    /// Whether it has no worktree: its creation is pending, and Git has not
    /// created one whose admin directory it recorded.
    pub fn unborn(&self) -> bool {
        matches!(self, Self::Pending { git_dir: None, .. })
    }

    /// The base its creation recorded, which a pending one may lack.
    pub fn base(&self) -> Option<&Base> {
        match self {
            Self::Pending { base, .. } => base.as_ref(),
            Self::Created { base, .. } => Some(base),
        }
    }

    /// The ref that named its base, if its creation recorded one.
    pub fn base_ref(&self) -> Option<&str> {
        self.base()?.reference.as_deref()
    }

    /// The admin directory its creation recorded, which a pending one may
    /// lack.
    pub fn git_dir(&self) -> Option<&Path> {
        match self {
            Self::Pending { git_dir, .. } => git_dir.as_deref(),
            Self::Created { git_dir, .. } => Some(git_dir),
        }
    }
}

/// The commit a workspace was created from, and the ref that named it, if
/// any, which `shoal diff` compares against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Base {
    pub commit: CommitId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// What a workspace's preparation waits for before it creates the worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "for", rename_all = "snake_case")]
pub enum PreparationWait {
    /// The work its agent waits for, by name or URL.
    Blockers { blocked_by: Vec<String> },
    /// A branch of the space its `--base` names, by that space's name.
    Base { space: String },
    /// Free disk space, which is below the warning threshold or unread.
    Disk,
    /// `shoal setup`, since a stop or the cancelled start of its agent
    /// stopped it.
    Stopped,
}

/// What it waits for, as in `the preparation waits for api, #12`.
impl std::fmt::Display for PreparationWait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Blockers { blocked_by } => f.write_str(&blocked_by.join(", ")),
            Self::Base { space } => write!(f, "the branch of {space}"),
            Self::Disk => f.write_str("disk space"),
            Self::Stopped => f.write_str("`shoal setup`"),
        }
    }
}

/// What a workspace has checked out: its branch, or the commit it was
/// created at without one.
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

/// The CPU and memory a workspace's processes use, from the daemon's latest
/// sample of the processes carrying its identity.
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
    /// What the space's agent uses itself: its AI tool, language servers
    /// and shells, without the commands its space runs.
    pub fn agent_memory_bytes(&self) -> u64 {
        self.memory_bytes.saturating_sub(self.command_memory_bytes)
    }
}

fn is_zero(bytes: &u64) -> bool {
    *bytes == 0
}

/// The commit a workspace without a branch started at, and what named it.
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

    /// The commit as `3f2a9c1`, or `3f2a9c1 (v1.4.0)` with what it was made
    /// for.
    pub fn label(&self) -> String {
        let short = self.commit.abbreviated(7);
        match &self.made_for {
            Some(made_for) => format!("{short} ({made_for})"),
            None => short.to_owned(),
        }
    }
}

/// The workspace a copy was made from and the copy's starting checkpoint,
/// which keeps what it started with for as long as the copy exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CopiedFrom {
    /// The workspace copied; `None` once it is removed.
    pub workspace: Option<WorkspaceRef>,
    /// That workspace's checkpoint the copy started from; `None` for a copy
    /// of its files at the time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<CheckpointNumber>,
    /// The number of the copy's own checkpoint of what it started with.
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
    /// Whether the copy took its source's files, ignored ones included,
    /// rather than a checkpoint's.
    pub fn took_files(&self) -> bool {
        self.checkpoint.is_none()
    }
}

/// What a workspace at a commit was created for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MadeFor {
    /// A branch or tag, by the name it was given.
    Ref(String),
    /// A PR's head, by its number.
    Pr(crate::forge::numbers::PullNumber),
}

impl std::fmt::Display for MadeFor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ref(name) => f.write_str(name),
            Self::Pr(number) => write!(f, "PR #{number}"),
        }
    }
}

/// Another workspace a record refers to, with its current name and branch.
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

    /// Its repository, which every workspace has.
    pub fn repository_id(&self) -> &RepositoryId {
        &self.repository.id
    }

    /// A new workspace's record, with an ID of its own.
    pub fn new_record(
        repository_id: RepositoryId,
        name: SpaceName,
        path: PathBuf,
        head: Head,
        state: WorkspaceState,
    ) -> Self {
        Self::record(SpaceId::generate(), repository_id, name, path, head, state)
    }

    /// The record of the workspace `id`, its worktree at `path`, with
    /// nothing else known of it.
    pub fn record(
        id: SpaceId,
        repository_id: RepositoryId,
        name: SpaceName,
        path: PathBuf,
        head: Head,
        state: WorkspaceState,
    ) -> Self {
        let workdir = Workdir::Worktree {
            workspace: WorkspaceRef {
                id: id.clone(),
                name: name.clone(),
                branch: head.branch().cloned(),
            },
            path: path.clone(),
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
            reads: Vec::new(),
            workdir,
            space_state: SpaceState::of(&SpaceSnapshot::workspace(state)),
            repository: SpaceRepository {
                id: repository_id,
                worktree: Worktree {
                    path,
                    head,
                    copied_from: None,
                    state,
                    error: None,
                    checkout: Checkout::UNRECORDED,
                    latest_review: None,
                    setup_skipped: false,
                    preparation_waits: None,
                    base_workspace: None,
                    builds_on: None,
                    stacked_workspaces: Vec::new(),
                    usage: None,
                    job: None,
                },
            },
        }
    }

    /// The reference other records give to it.
    pub fn reference(&self) -> WorkspaceRef {
        WorkspaceRef {
            id: self.id.clone(),
            name: self.name.clone(),
            branch: self.branch().cloned(),
        }
    }

    /// Its branch, refusing a workspace at a commit for `action`, which
    /// needs one.
    pub fn require_branch(&self, action: &str) -> anyhow::Result<&BranchName> {
        match &self.head {
            Head::Branch(branch) => Ok(branch),
            Head::Commit(_) => Err(no_branch(&self.name, action)),
        }
    }

    /// What names its work where a branch would: its branch, or the name
    /// of a workspace at a commit.
    pub fn branch_or_name(&self) -> &str {
        match &self.head {
            Head::Branch(branch) => branch.as_str(),
            Head::Commit(_) => &self.name,
        }
    }

    /// True when `path` (canonical) lies inside this worktree.
    pub fn contains(&self, path: &Path) -> bool {
        std::fs::canonicalize(&self.path).is_ok_and(|root| path.starts_with(root))
    }

    /// The most deeply nested workspace containing `path`.
    pub fn innermost<'a>(workspaces: &'a [Workspace], path: &Path) -> Option<&'a Workspace> {
        workspaces
            .iter()
            .filter(|w| w.contains(path))
            .max_by_key(|w| w.path.components().count())
    }
}

/// The refusal of `action` in the workspace `name`, which is at a commit and
/// has no branch.
pub fn no_branch(name: &str, action: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "workspace {name} is at a commit and has no branch; {action} needs a branch, which shoal branch create gives it"
    )
}

/// A workspace on an existing branch, and whether it was already open.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct OpenedWorkspace {
    pub workspace: Workspace,
    pub reused: bool,
}

/// What `shoal refresh` did to a workspace: the HEAD it had and has, and
/// what it was brought up to date with.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Refreshed {
    pub workspace: Workspace,
    /// What it was made from, as Git or Shoal names it, such as `main`,
    /// `origin/topic`, `PR #9's head` or `tag v1.4.0`.
    pub target: String,
    pub from: CommitId,
    pub to: CommitId,
    /// Whether nothing moved, since it already had what `target` has, or
    /// what it was made from never moves.
    pub up_to_date: bool,
    /// Whether its setup is to run again, since its source's files replaced
    /// what its setup wrote.
    pub setup: bool,
}

/// A branch a new workspace can take, local or on a remote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Branch {
    pub name: BranchName,
    pub remote: Option<String>,
}

/// The name of the directory at `path`, its last part.
pub(super) fn directory_name(path: &Path) -> &str {
    (path.file_name())
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
