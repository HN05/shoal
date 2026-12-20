//! What the worker of an approved push and the daemon exchange: the worker
//! reports what its push did, and the daemon, which records where the push
//! stands, answers with the step to take next. `docs/design/permissions.md`
//! (The recorded push) describes the steps.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;

use crate::approvals::PushSpecification;
use crate::protocol::operations::Failure;

/// What the worker of an approved push reports: that it began, or what its
/// push did.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ApprovedPushEvent {
    /// The worker began, and asks for its first step.
    Begun,
    /// The remote has the approved commit at the approved destination.
    Pushed,
    /// A check found that the remote lacks the push.
    Unpushed,
    Failed {
        failure: Failure,
    },
}

/// The step the daemon has the worker of an approved push take next, or
/// that the push ended. Its operation ends with what the daemon recorded.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ApprovedPushAction {
    /// Push exactly `push` from `workspace`, unless its remote has it
    /// already.
    Push {
        workspace: SpaceId,
        push: PushSpecification,
    },
    /// Only check whether the remote has `push`, which a cancel keeps from
    /// being pushed.
    Check {
        workspace: SpaceId,
        push: PushSpecification,
    },
    End,
}
