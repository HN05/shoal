//! What the worker of `shoal pr open` and the daemon exchange: the worker
//! reports what a step did, and the daemon, which records where the PR
//! opening stands, answers with the step to take next.
//! `docs/design/links.md` (The recorded opening) describes the steps.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use crate::forge::items::create::PullOptions;
use crate::links::OpenOutcome;
use crate::protocol::operations::Failure;

shoal_states::states! {
    /// A step the worker of a PR opening takes.
    PullOpeningStep {
        Push => "push",
        Open => "open",
    }
}

/// What the worker of a PR opening reports: that it began, or what a step
/// did.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PullOpeningEvent {
    /// The worker began, and asks for its first step.
    Begun,
    /// The branch is on its remote, unless the `push` permission holds the
    /// push for the user, as `held` says.
    Pushed { held: bool },
    /// The PR opened, an open one was linked, or what waits for the user
    /// was proposed.
    Opened { outcome: OpenOutcome },
    Failed {
        step: PullOpeningStep,
        failure: Failure,
    },
}

/// The step the daemon has the worker of a PR opening take next, or that
/// the opening ended. Its operation ends with what the daemon recorded.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PullOpeningAction {
    /// Check that a PR with `labels` may open from `workspace`, then push
    /// its branch unless the `push` permission holds the push.
    Push {
        workspace: SpaceId,
        labels: Vec<String>,
    },
    /// Find or open the PR of `workspace`'s branch with `options`, or
    /// propose it; `held` says the push step found the push held.
    Open {
        workspace: SpaceId,
        options: PullOptions,
        held: bool,
    },
    End,
}
