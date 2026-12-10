use shoal_protocol::approvals::{
    ApprovalNumber, ApprovalRequest, ProposalDecision, PushSpecification,
};

use std::collections::BTreeMap;

use shoal_protocol::tool_calls::{ToolCall, ToolCallVerdict};

use anyhow::Result;

use crate::connection::{Daemon, request};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::{
    config::permissions::PermissionKey,
    links::{BranchPush, PushOutcome},
    protocol::ApprovalMethod,
};

pub async fn list(
    daemon: &impl Daemon,
    space: Option<SpaceSelector>,
) -> Result<Vec<ApprovalRequest>> {
    request(daemon, ApprovalMethod::ListApprovals { space }).await
}

pub async fn show(daemon: &impl Daemon, number: ApprovalNumber) -> Result<Box<ApprovalRequest>> {
    request(daemon, ApprovalMethod::ShowApproval { number }).await
}

/// Approve or deny the request `number`, which `shown` names when the user
/// chose it from a list, so a request reusing its number is refused. Only
/// proposals take `details`; an approval runs with `env`.
pub async fn decide(
    daemon: &impl Daemon,
    number: ApprovalNumber,
    approve: bool,
    shown: Option<Box<ApprovalRequest>>,
    details: ProposalDecision,
    env: BTreeMap<String, String>,
) -> Result<Box<ApprovalRequest>> {
    let method = ApprovalMethod::DecideApproval {
        number,
        approve,
        shown,
        details,
        env: Some(env),
    };
    request(daemon, method).await
}

pub async fn escalate(
    daemon: &impl Daemon,
    space: SpaceSelector,
    number: ApprovalNumber,
    shown: Option<Box<ApprovalRequest>>,
) -> Result<Box<ApprovalRequest>> {
    let method = ApprovalMethod::EscalateApproval {
        space,
        number,
        shown,
    };
    request(daemon, method).await
}

pub async fn withdraw(
    daemon: &impl Daemon,
    space: SpaceSelector,
    number: ApprovalNumber,
) -> Result<Box<ApprovalRequest>> {
    request(daemon, ApprovalMethod::WithdrawApproval { space, number }).await
}

/// Lets this process take `action`, which the permission `key` governs, in
/// `repository`, as its space's permission allows: at once, once approved,
/// or not at all. While approval is pending, it fails with the request.
/// An approval returns a scope token for the process's later requests,
/// which take the actions `key` governs without asking again.
pub async fn authorize(
    daemon: &impl Daemon,
    key: PermissionKey,
    action: String,
    repository: Option<shoal_protocol::repository::Selector>,
) -> Result<Option<shoal_protocol::scope_tokens::ScopeToken>> {
    let method = ApprovalMethod::AuthorizeAction {
        key,
        action,
        repository,
    };
    request(daemon, method).await
}

/// The verdict on the tool call `call` of the agent this process serves
/// over ACP: allow or reject it, or wait for the approval request it made,
/// whose decision asking again gives once it is made.
pub async fn ask_tool_call(daemon: &impl Daemon, call: ToolCall) -> Result<ToolCallVerdict> {
    request(daemon, ApprovalMethod::AskToolCall { call }).await
}

/// Let this process's command `action` read or control each space `asking`
/// names, outside its subtree, as its permission for the question,
/// `read_any_space` or `control_any_space`, allows: at once, after approval of each, or not
/// at all. While an approval is pending, it fails with a request. The
/// approvals return a scope token for the process's later requests, which
/// reach those spaces.
pub async fn authorize_reach(
    daemon: &impl Daemon,
    action: String,
    asking: Vec<shoal_protocol::approvals::Asking>,
) -> Result<Option<shoal_protocol::scope_tokens::ScopeToken>> {
    let method = ApprovalMethod::AuthorizeReach { action, asking };
    request(daemon, method).await
}

pub async fn push_held(daemon: &impl Daemon, workspace: SpaceSelector) -> Result<bool> {
    let BranchPush { held } = request(daemon, ApprovalMethod::BranchPush { workspace }).await?;
    Ok(held)
}

pub async fn request_push(
    daemon: &impl Daemon,
    workspace: SpaceSelector,
    push: PushSpecification,
) -> Result<PushOutcome> {
    request(daemon, ApprovalMethod::RequestPush { workspace, push }).await
}

pub async fn finish_push(
    daemon: &impl Daemon,
    key: String,
    operation: String,
    failure: Option<String>,
) -> Result<Box<ApprovalRequest>> {
    let method = ApprovalMethod::FinishPush {
        key,
        operation,
        failure,
    };
    request(daemon, method).await
}
