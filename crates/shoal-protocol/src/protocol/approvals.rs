use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};
use crate::approvals::ApprovalNumber;
use crate::space_names::SpaceSelector;

/// Requests about approval requests and their decisions.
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
        /// Edits, a reason or a duplicate, for proposals only.
        #[serde(default)]
        details: crate::approvals::ProposalDecision,
        /// The environment approving a push pushes in, the user's without
        /// its secrets; the daemon's without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        env: Option<std::collections::BTreeMap<String, String>>,
    },
    /// Pass a request the space `space` decides on to the space above it, or
    /// to the user.
    EscalateApproval {
        space: SpaceSelector,
        number: ApprovalNumber,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shown: Option<Box<crate::approvals::ApprovalRequest>>,
    },
    /// Withdraw the pending approval request `number` of the space
    /// `space`, which its agent no longer needs.
    WithdrawApproval {
        space: SpaceSelector,
        number: ApprovalNumber,
    },
    /// Whether the `push` permission holds back the push of the workspace's
    /// branch that `shoal pr open` would run.
    BranchPush {
        workspace: SpaceSelector,
    },
    /// Push `push` from the workspace at once, or record it for the user's
    /// approval; `git push` from an agent asks this.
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
            | Self::AuthorizeReach { .. }
            | Self::FinishPush { .. } => false,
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
            | Self::AuthorizeReach { .. }
            | Self::FinishPush { .. } => false,
        }
    }
}

impl ApprovalMethod {
    /// A decision goes to the request's machine, waiting for it while it is
    /// offline. An action's authorization and a push's end stay with the
    /// caller.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::DecideApproval { .. } => Forwarding::Queued,
            Self::ListApprovals { .. }
            | Self::ShowApproval { .. }
            | Self::EscalateApproval { .. }
            | Self::WithdrawApproval { .. }
            | Self::BranchPush { .. }
            | Self::RequestPush { .. } => Forwarding::Online,
            Self::AuthorizeAction { .. }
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
            | Self::AuthorizeReach { .. }
            | Self::FinishPush { .. } => None,
        }
    }
}
