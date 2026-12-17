//! What a preparation's worker and the daemon exchange: the worker reports
//! what a step did, and the daemon, which records where the preparation
//! stands and ends its operation, answers with the step to take next.
//! `docs/design/spaces.md` (Recorded steps) describes the steps.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Failure, QueuedLaunch};
use crate::forge::items::reference::ItemInput;
use crate::model::QueueEntry;

shoal_states::states! {
    /// A step a preparation's worker takes.
    PreparationStep {
        Create => "create",
        SetUp => "set_up",
        Link => "link",
        RunHook => "run_hook",
        Queue => "queue",
        Defer => "defer",
    }
}

/// What a preparation's worker reports: that it began, or how a step went.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PreparationEvent {
    /// The worker began, and asks for its first step.
    Begun,
    Done {
        step: PreparationStep,
        /// The queue entry of the agent the queuing step queued.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<Box<QueueEntry>>,
    },
    Failed {
        step: PreparationStep,
        failure: Failure,
    },
}

/// The step the daemon has a preparation's worker take next.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PreparationAction {
    /// Create the worktree the workspace has yet to get.
    Create,
    /// Run the setup command, then start the containers that start with
    /// setup, for the agent that starts there when `for_agent`.
    SetUp {
        for_agent: bool,
    },
    /// Link `pr` as the PR the workspace works on. A refused link only
    /// warns.
    Link {
        pr: ItemInput,
    },
    /// Run the post-setup hook, unless the workspace was created without
    /// setup, then let the agents that wait for its setup start.
    RunHook,
    Queue {
        launch: Box<QueuedLaunch>,
    },
    /// Leave `launch` in the queue until a retried setup readies the
    /// workspace, linking `pr` once it starts. A refusal only warns.
    Defer {
        launch: Box<QueuedLaunch>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr: Option<ItemInput>,
    },
    /// The preparation ended, and the worker exits.
    End,
}

impl PreparationAction {
    /// The step the action takes, which its result reports; none once the
    /// preparation ended.
    pub fn step(&self) -> Option<PreparationStep> {
        Some(match self {
            Self::Create => PreparationStep::Create,
            Self::SetUp { .. } => PreparationStep::SetUp,
            Self::Link { .. } => PreparationStep::Link,
            Self::RunHook => PreparationStep::RunHook,
            Self::Queue { .. } => PreparationStep::Queue,
            Self::Defer { .. } => PreparationStep::Defer,
            Self::End => return None,
        })
    }
}
