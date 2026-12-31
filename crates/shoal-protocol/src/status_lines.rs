use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::Selector;

use crate::forge::activity::status::{PrStatus, ReviewState};
use crate::forge::ci::check_state::CheckState;
use crate::forge::items::item::ItemState;
use crate::list_status::ListStatus;
use crate::space_names::SpaceName;
use crate::threads::{OutcomeKind, ThreadKind};

/// A page of status lines, one per entity that the selectors name, in the
/// order [`crate::entities::Members`] lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StatusLines {
    pub lines: Vec<StatusLine>,
    /// How many the selectors name in all.
    pub total: usize,
    /// The member after which the next page starts; none on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Selector>,
    /// Each source that listed only its newest members, whose older
    /// members the set may lack.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StatusLine {
    pub selector: Selector,
    pub line: Line,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Line {
    Space(SpaceLine),
    /// A task's space, such as a waiting CI job's or a seed build's.
    Task(TaskLine),
    Machine(MachineLine),
    Repository(RepositoryLine),
    Issue(IssueLine),
    Pr(PrLine),
    Ci(RunLine),
    Thread(ThreadLine),
    Post(PostLine),
    Alert(AlertLine),
    Approval(ApprovalLine),
    Review(ReviewLine),
    /// An entity whose state could not be read, with why.
    Unread {
        error: String,
    },
}

impl Line {
    /// What names the entity in words: its name or title, the workflow of a
    /// CI run, or an alert's message.
    pub fn name(&self) -> Option<String> {
        let name = match self {
            Self::Space(space) => space.name.to_string(),
            Self::Task(task) => task.name.to_string(),
            Self::Machine(machine) => machine.name.clone(),
            Self::Repository(repository) => repository.name.clone(),
            Self::Issue(issue) => issue.title.clone(),
            Self::Pr(pr) => pr.title.clone(),
            Self::Ci(run) => run.workflow.clone()?,
            Self::Thread(thread) => thread.name.clone(),
            Self::Post(post) => post.text.clone(),
            Self::Alert(alert) => alert.message.clone(),
            Self::Approval(approval) => approval.name.clone(),
            Self::Review(_) | Self::Unread { .. } => return None,
        };
        Some(name)
    }

    /// The entity's state in one word, such as `working`, `draft` or
    /// `failed`; none for a kind without one.
    pub fn state(&self) -> Option<String> {
        let state = match self {
            Self::Space(space) => space.status.to_string(),
            Self::Task(task) => task.status.to_string(),
            Self::Machine(machine) if machine.online => "online".to_owned(),
            Self::Machine(_) => "offline".to_owned(),
            Self::Issue(issue) => issue.state.to_string(),
            Self::Pr(pr) => match (pr.state.state?, pr.state.draft) {
                (ItemState::Open, true) => "draft".to_owned(),
                (state, _) => state.to_string(),
            },
            Self::Ci(run) => run.state.to_string(),
            Self::Thread(thread) => match thread.resolved {
                Some(outcome) => outcome.to_string(),
                None => "open".to_owned(),
            },
            Self::Alert(alert) if alert.read => "read".to_owned(),
            Self::Alert(_) => "unread".to_owned(),
            Self::Approval(approval) => approval.status.to_string(),
            Self::Repository(_) | Self::Post(_) | Self::Review(_) | Self::Unread { .. } => {
                return None;
            }
        };
        Some(state)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceLine {
    pub name: SpaceName,
    pub worktree: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::config::modes::ModeName>,
    /// The profile its agent runs, or ran last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::Agent>,
    pub status: ListStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<Selector>,
    /// The PRs it links as assigned or opened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prs: Vec<LinkedPr>,
    /// What its progress records as blocking it or one of its steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<Blocking>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TaskLine {
    pub name: SpaceName,
    pub task: crate::model::SpaceTask,
    pub status: ListStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Blocking {
    Entity {
        selector: Selector,
    },
    /// What has no selector, such as a launch or an item of a repository
    /// no machine registers.
    Named {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LinkedPr {
    pub selector: Selector,
    pub state: PrState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MachineLine {
    pub name: String,
    pub online: bool,
    /// The spaces on it whose agents run.
    pub agents: usize,
    /// The bytes of memory new work may use, where it reported them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_free: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RepositoryLine {
    pub name: String,
    pub spaces: usize,
    /// None where this machine does not read its forge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_prs: Option<usize>,
    /// Whether the forge listed only its newest open PRs, so more exist.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more_prs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IssueLine {
    pub title: String,
    pub state: ItemState,
    /// The spaces whose own work it is.
    pub spaces: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrLine {
    pub title: String,
    pub state: PrState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PrState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<ItemState>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// Where the repository's merge queue holds the PR, if it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<QueuePlace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<Checks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewState>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub conflicts: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

shoal_states::states!(QueuePlace {
    Queued => "queued",
    InBatch => "in_batch",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Checks {
    Passed,
    Pending,
    Failed { names: Vec<String> },
}

impl PrState {
    pub fn of(status: &PrStatus, draft: bool) -> Self {
        Self {
            state: status.state,
            draft,
            queue: None,
            checks: Checks::of(status),
            review: status.review,
            conflicts: status.merge_conflicts == Some(true),
            error: (!status.errors.is_empty()).then(|| status.errors.join("; ")),
        }
    }
}

impl Checks {
    /// A failed check outweighs a pending one, and a pending one or a run
    /// that waits for approval outweighs those that passed.
    pub fn of(status: &PrStatus) -> Option<Self> {
        let failed: Vec<String> = (status.checks.iter())
            .filter(|check| outcome(check.result) == Outcome::Failed)
            .map(|check| check.name.clone())
            .collect();
        if !failed.is_empty() {
            return Some(Self::Failed { names: failed });
        }
        let pending = (status.checks.iter()).any(|check| outcome(check.result) == Outcome::Pending);
        if pending || !status.waiting_runs.is_empty() {
            return Some(Self::Pending);
        }
        (!status.checks.is_empty()).then_some(Self::Passed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Passed,
    Pending,
    Failed,
}

/// A check that asks for action fails until someone acts, and a stale one
/// waits for a new run. One a forge reports completed without a
/// conclusion finished without failing.
fn outcome(state: CheckState) -> Outcome {
    match state {
        CheckState::Success
        | CheckState::Neutral
        | CheckState::Skipped
        | CheckState::Warning
        | CheckState::Completed => Outcome::Passed,
        CheckState::Pending
        | CheckState::Queued
        | CheckState::InProgress
        | CheckState::Waiting
        | CheckState::Requested
        | CheckState::Expected
        | CheckState::Stale => Outcome::Pending,
        CheckState::Failure
        | CheckState::Error
        | CheckState::TimedOut
        | CheckState::StartupFailure
        | CheckState::Cancelled
        | CheckState::ActionRequired => Outcome::Failed,
    }
}

shoal_states::states!(RunState {
    Queued => "queued",
    Running => "running",
    Passed => "passed",
    Failed => "failed",
    Cancelled => "cancelled",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunLine {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    pub state: RunState,
    /// The jobs that failed, where the forge lists them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_jobs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadLine {
    pub name: String,
    pub thread: ThreadKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<OutcomeKind>,
    /// Whose post the open thread waits for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_on: Option<Party>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "party")]
pub enum Party {
    User,
    Shoal,
    Space {
        selector: Selector,
    },
    /// A space without a number, such as a removed one.
    Unnumbered {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AlertLine {
    pub from: Party,
    /// Each recipient the caller reads it of.
    pub to: Vec<Party>,
    /// Whether each of them read it.
    pub read: bool,
    /// The first line of its message.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PostLine {
    pub from: Party,
    /// The first line of its text.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewLine {
    pub workspace: SpaceName,
    /// Its state with what it found, as `shoal review ls` shows it.
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ApprovalLine {
    pub name: String,
    pub status: crate::approvals::DecisionStatus,
}

#[cfg(test)]
mod tests;
