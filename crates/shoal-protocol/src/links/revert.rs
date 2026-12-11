//! What a revert's worker and the daemon exchange: the worker reports what
//! a step did, and the daemon, which records where the revert stands,
//! answers with the step to take next. `docs/design/forge.md` (Reverts)
//! describes the steps.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_refs::{BranchName, CommitId};

use crate::forge::items::{create::PullOptions, reference::ItemRef, revert::MergeFacts};
use crate::links::OpenOutcome;
use crate::model::Workspace;

shoal_states::states! {
    /// A step a revert's worker takes.
    RevertStep {
        Ask => "ask",
        Create => "create",
        Prepare => "prepare",
        Revert => "revert",
        Open => "open",
        Finish => "finish",
        Remove => "remove",
    }
}

/// What a revert's worker reports: that it began, or what a step did.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum RevertEvent {
    /// The worker began, and asks for its first step.
    Begun,
    Created {
        workspace: SpaceId,
    },
    /// Setup readied the workspace, whose HEAD is `start`.
    Prepared {
        start: CommitId,
    },
    Reverted,
    /// The PR opened or was proposed, by the forge or from the workspace.
    Opened {
        outcome: OpenOutcome,
    },
    Finished,
    Removed,
    Failed {
        step: RevertStep,
        message: String,
    },
}

/// The step the daemon has a revert's worker take next, or how the revert
/// ended.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RevertAction {
    /// Have the forge revert `pr`, as the space `space` asks.
    Ask {
        space: SpaceId,
        pr: ItemRef,
        options: PullOptions,
    },
    /// Create the workspace `id`, named `name` on the branch of that name,
    /// from `base` below `parent`.
    Create {
        id: SpaceId,
        parent: SpaceId,
        repository: RepositoryId,
        name: String,
        base: BranchName,
    },
    Prepare {
        workspace: SpaceId,
    },
    /// Commit the revert of `merged` with `message` on `start`.
    Revert {
        workspace: SpaceId,
        merged: MergeFacts,
        message: String,
        start: CommitId,
    },
    Open {
        workspace: SpaceId,
        options: PullOptions,
    },
    Finish {
        workspace: SpaceId,
    },
    Remove {
        workspace: SpaceId,
    },
    End(RevertEnd),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "end", rename_all = "snake_case")]
pub enum RevertEnd {
    /// The PR opened or was proposed, as the worker's `Opened` reported,
    /// from `workspace` where Git made the revert. `warning` says what
    /// went wrong after it opened.
    Opened {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<SpaceId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    Failed {
        message: String,
    },
}

/// What a revert's operation ends with: the PR it opened or proposed, and
/// the workspace Git made it in. A worker that a restarted daemon started
/// after the PR opened knows no outcome; an alert names the PR instead.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RevertOutcome {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<OpenOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Box<Workspace>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}
