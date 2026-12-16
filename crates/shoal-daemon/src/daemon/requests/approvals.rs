//! The daemon's answers to [`ApprovalMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_daemon_base::permitted_actions::Action;
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    approvals::ApprovalRequest,
    item_numbers::ItemNumber,
    scope::{Caller, Scoped, denied, inspect_owner},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{ApprovalMethod, Body};
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::approvals::{ApprovalNumber, Reached};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: ApprovalMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        ApprovalMethod::WithdrawApproval { space, number } => {
            let number = approval_number(manager, caller, number).await?;
            Body::ApprovalRequest(Box::new(
                manager
                    .coordination
                    .withdraw_approval(&**manager, &space, number)
                    .await?,
            ))
        }
        ApprovalMethod::ListApprovals { space } => {
            let mut requests = manager.shown_approvals(space.as_ref()).await?;
            (manager.coordination)
                .mark_decidable(&**manager, caller, &mut requests)
                .await?;
            Body::ApprovalRequests(requests)
        }
        ApprovalMethod::ShowApproval { number } => {
            let number = approval_number(manager, caller, number).await?;
            let mut request = show_approval(manager, caller, number).await?;
            (manager.coordination)
                .mark_decidable(&**manager, caller, std::slice::from_mut(&mut request))
                .await?;
            Body::ApprovalRequest(Box::new(request))
        }
        ApprovalMethod::DecideApproval {
            number,
            approve,
            shown,
            details,
            env,
        } => {
            let number = approval_number(manager, caller, number).await?;
            Body::ApprovalRequest(Box::new(
                manager
                    .coordination
                    .decide_approval_as(
                        &**manager,
                        caller,
                        number,
                        approve,
                        shown.map(|shown| *shown),
                        details,
                        env,
                    )
                    .await?,
            ))
        }
        ApprovalMethod::RequestPush { workspace, push } => Body::Push(
            manager
                .links
                .request_push(&**manager, &workspace, push, caller)
                .await?,
        ),
        ApprovalMethod::AuthorizeAction {
            key,
            action,
            repository,
        } => {
            let repository = match repository {
                Some(repository) => Some(manager.repositories.repository(&repository).await?.id),
                None => None,
            };
            let action = Action {
                repository,
                ..Action::new(key, action)
            };
            Body::Granted(
                manager
                    .coordination
                    .grant_action(&**manager, caller, action)
                    .await?,
            )
        }
        ApprovalMethod::AskToolCall { call } => Body::ToolCallVerdict(
            manager
                .coordination
                .ask_tool_call(&**manager, caller, &call)
                .await?,
        ),
        ApprovalMethod::AuthorizeReach { action, asking } => {
            let mut numbered = Vec::new();
            for asking in asking {
                let shown = shown_reached(manager, &asking.reached).await?;
                numbered.push((asking, shown));
            }
            Body::Granted(
                manager
                    .coordination
                    .grant_reach(&**manager, caller, &action, &numbered)
                    .await?,
            )
        }
        ApprovalMethod::FinishPush {
            key,
            operation,
            failure,
        } => Body::ApprovalRequest(Box::new(
            manager
                .links
                .finish_approved_push(&**manager, &key, &operation, failure)
                .await?,
        )),
        ApprovalMethod::PassOnMoved { moved } => {
            let passed = manager.coordination.pass_on_moved(&**manager, &moved);
            passed.await?;
            Body::Ok
        }
        ApprovalMethod::EscalateApproval {
            space,
            number,
            shown,
        } => {
            let number = approval_number(manager, caller, number).await?;
            Body::ApprovalRequest(Box::new(
                manager
                    .coordination
                    .escalate_approval(
                        &**manager,
                        caller,
                        &space,
                        number,
                        shown.map(|shown| *shown),
                    )
                    .await?,
            ))
        }
    }))
}

/// How text for people names `reached`: a space by its number, wherever it
/// runs, or a worktree of this machine by its number.
async fn shown_reached(manager: &Manager, reached: &Reached) -> Result<String> {
    match reached {
        Reached::Space { space } => {
            let number = match space.is_root() {
                true => SpaceNumber::new(0),
                false => {
                    let selector = SpaceSelector::id(space);
                    manager
                        .spaces
                        .space_anywhere(manager, &selector)
                        .await?
                        .number()
                }
            };
            Ok(format!("space {}", Selector::from(number)))
        }
        Reached::Worktree { worktree } => {
            let number = manager.spaces.worktree_number(worktree).await?;
            Ok(format!("worktree {number}"))
        }
    }
}

impl Checked for ApprovalMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::WithdrawApproval { .. } | Self::RequestPush { .. } => Some(TargetCheck::Space),
            Self::ListApprovals { .. }
            | Self::ShowApproval { .. }
            | Self::DecideApproval { .. }
            | Self::EscalateApproval { .. }
            | Self::AuthorizeAction { .. }
            | Self::AskToolCall { .. }
            | Self::AuthorizeReach { .. }
            | Self::FinishPush { .. }
            | Self::PassOnMoved { .. } => None,
        }
    }
}

impl Scoped for ApprovalMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            ApprovalMethod::ListApprovals { space } => Some(caller.own_by_default(space)),
            ApprovalMethod::ShowApproval { number } => {
                let number = approval_number(manager, caller, *number).await?;
                show_approval(manager, caller, number).await?;
                None
            }
            ApprovalMethod::DecideApproval { number, shown, .. } => {
                let number = approval_number(manager, caller, *number).await?;
                shown.get_or_insert(Box::new(
                    manager
                        .coordination
                        .routed_approval(manager, caller, number)
                        .await?,
                ));
                None
            }
            ApprovalMethod::EscalateApproval { space, .. } => Some(space),
            ApprovalMethod::WithdrawApproval { space, .. } => Some(space),
            ApprovalMethod::RequestPush { workspace, .. } => Some(workspace),
            // The caller's own permission decides it, for a space it may
            // not reach yet.
            ApprovalMethod::AuthorizeAction { .. }
            | ApprovalMethod::AskToolCall { .. }
            | ApprovalMethod::AuthorizeReach { .. } => None,
            // Only the push the user approved, which runs unscoped, ends it.
            ApprovalMethod::FinishPush { .. } => return Err(denied()),
            // Only another machine's daemon sends it, as the user.
            ApprovalMethod::PassOnMoved { .. } => return Err(denied()),
        })
    }

    fn need(&self) -> Need {
        match self {
            ApprovalMethod::ListApprovals { .. } | ApprovalMethod::ShowApproval { .. } => {
                Need::ReadControlled(Reading::Only)
            }
            ApprovalMethod::DecideApproval { .. }
            | ApprovalMethod::WithdrawApproval { .. }
            | ApprovalMethod::RequestPush { .. }
            | ApprovalMethod::AuthorizeAction { .. }
            | ApprovalMethod::AskToolCall { .. }
            | ApprovalMethod::AuthorizeReach { .. }
            | ApprovalMethod::FinishPush { .. }
            | ApprovalMethod::PassOnMoved { .. } => Need::Control,
            ApprovalMethod::EscalateApproval { .. } => Need::Own,
        }
    }
}

/// The whole number of the request `number` names, whose own number
/// names one of the caller's space.
async fn approval_number(
    manager: &Manager,
    caller: &Caller,
    number: ApprovalNumber,
) -> Result<ItemNumber> {
    let own = match number {
        ApprovalNumber::Own(_) => {
            (manager.spaces.find_space(&caller.space_id).await?).map(|space| space.number)
        }
        ApprovalNumber::Full(_) => None,
    };
    number.resolve(own)
}

/// Return the snapshot whose owner was checked, including after authorization.
async fn show_approval(
    manager: &Manager,
    caller: &Caller,
    number: ItemNumber,
) -> Result<ApprovalRequest> {
    let request = manager.coordination.show_approval(number).await?;
    inspect_owner(manager, caller, &request.space_id, "approval requests").await?;
    Ok(request)
}

#[cfg(test)]
mod tests;
