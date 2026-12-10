use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};
use crate::approvals::ApprovalNumber;
use crate::space_names::SpaceSelector;
use shoal_ids::space_ids::SpaceId;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMethod {
    ListApprovals {
        space: Option<SpaceSelector>,
    },
    ShowApproval {
        number: ApprovalNumber,
    },
    /// `shown` is the request the user was shown, which a later request
    /// reusing its number does not match.
    DecideApproval {
        number: ApprovalNumber,
        approve: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shown: Option<Box<crate::approvals::ApprovalRequest>>,
        #[serde(default)]
        details: crate::approvals::ProposalDecision,
        /// The environment approving a push pushes in, the user's without
        /// its secrets; the daemon's without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<std::collections::BTreeMap<String, String>>,
    },
    EscalateApproval {
        space: SpaceSelector,
        number: ApprovalNumber,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shown: Option<Box<crate::approvals::ApprovalRequest>>,
    },
    WithdrawApproval {
        space: SpaceSelector,
        number: ApprovalNumber,
    },
    BranchPush {
        workspace: SpaceSelector,
    },
    RequestPush {
        workspace: SpaceSelector,
        push: crate::approvals::PushSpecification,
    },
    /// Let the caller take `action` itself, as its space's value for the
    /// permission `key` allows. An approval grants a scope token for the
    /// requests the action sends.
    AuthorizeAction {
        key: crate::config::permissions::PermissionKey,
        action: String,
        /// The registered repository the action is in, in whose config a
        /// chat without a repository resolves its permission.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository: Option<crate::repository::Selector>,
    },
    /// Decide the tool call `call` of the agent the caller serves over ACP,
    /// as its space's `agent_tool_calls` permission says. Asking again
    /// for a call whose request is pending gives its decision once made.
    AskToolCall {
        call: crate::tool_calls::ToolCall,
    },
    /// Let the caller's command `action` read or control each space
    /// `asking` names, outside the caller's subtree, with the spaces below
    /// it, as its permission for the question, `read_any_space` or
    /// `control_any_space`, allows. Once every one is approved, the
    /// approvals grant a scope token for the requests the command sends.
    AuthorizeReach {
        action: String,
        asking: Vec<crate::approvals::Asking>,
    },
    /// The push approval `key` started in `operation` has ended, failed
    /// with `failure` or done; a done push decides the request.
    FinishPush {
        key: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failure: Option<String>,
    },
    /// Pass on the pending requests here of the spaces at or below the
    /// space `moved` of the sending machine, which took another parent,
    /// whose decider is no longer above them. Only another machine's daemon
    /// sends it.
    PassOnMoved {
        moved: SpaceId,
    },
}

impl ApprovalMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListApprovals { .. } | Self::ShowApproval { .. } => true,
            Self::DecideApproval { .. }
            | Self::EscalateApproval { .. }
            | Self::WithdrawApproval { .. }
            | Self::BranchPush { .. }
            | Self::RequestPush { .. }
            | Self::AuthorizeAction { .. }
            | Self::AskToolCall { .. }
            | Self::AuthorizeReach { .. }
            | Self::FinishPush { .. }
            | Self::PassOnMoved { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::ListApprovals { .. } | Self::ShowApproval { .. } | Self::BranchPush { .. } => {
                true
            }
            Self::DecideApproval { .. }
            | Self::EscalateApproval { .. }
            | Self::WithdrawApproval { .. }
            | Self::RequestPush { .. }
            | Self::AuthorizeAction { .. }
            | Self::AskToolCall { .. }
            | Self::AuthorizeReach { .. }
            | Self::FinishPush { .. }
            | Self::PassOnMoved { .. } => false,
        }
    }
}

impl ApprovalMethod {
    /// A decision goes to the request's machine, and a move to every
    /// other machine, waiting for it while it is offline. An action's
    /// authorization and a push's end stay with the caller.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::DecideApproval { .. } | Self::PassOnMoved { .. } => Forwarding::Queued,
            Self::ListApprovals { .. }
            | Self::ShowApproval { .. }
            | Self::EscalateApproval { .. }
            | Self::WithdrawApproval { .. }
            | Self::BranchPush { .. }
            | Self::RequestPush { .. } => Forwarding::Online,
            Self::AuthorizeAction { .. }
            | Self::AskToolCall { .. }
            | Self::AuthorizeReach { .. }
            | Self::FinishPush { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            // A request of the caller's own space is on its machine.
            Self::ShowApproval { number }
            | Self::DecideApproval { number, .. }
            | Self::EscalateApproval { number, .. } => number.full().map(Target::Item),
            Self::ListApprovals { space: Some(space) } | Self::WithdrawApproval { space, .. } => {
                Some(Target::Space(space))
            }
            Self::BranchPush { workspace } | Self::RequestPush { workspace, .. } => {
                Some(Target::Space(workspace))
            }
            Self::ListApprovals { space: None }
            | Self::AuthorizeAction { .. }
            | Self::AskToolCall { .. }
            | Self::AuthorizeReach { .. }
            | Self::FinishPush { .. } => None,
            // The machine that keeps them is the one asked.
            Self::PassOnMoved { .. } => None,
        }
    }
}
