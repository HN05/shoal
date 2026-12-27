//! The daemon's answers to [`AssignmentMethod`] requests, who may send them,
//! and what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::Need;
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    alerts::ensure_tells,
    answer::Answer,
    scope::{Caller, Scoped, confine_target},
    stopped_work::PermissionTargets,
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{AssignmentMethod, Body};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::target_checks::CompletionEvent;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: AssignmentMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        AssignmentMethod::UndoDone { space } => {
            Body::Completion(manager.spaces.undo_space_done(&**manager, &space).await?)
        }
        AssignmentMethod::DiscardStoppedAgent { space, execution } => Body::DiscardedAgent(
            manager
                .agents
                .discard_space_agent(&**manager, &space, execution)
                .await?,
        ),
        AssignmentMethod::ChangeStoppedPermissions {
            agents,
            launches,
            change,
        } => {
            let targets = PermissionTargets {
                agents: &agents,
                launches: &launches,
            };
            (manager
                .agents
                .change_stopped_permissions(&**manager, targets, &change, caller))
            .await?;
            Body::Ok
        }
        AssignmentMethod::MarkReady { space, selection } => Body::ReadyOutcomes(
            manager
                .spaces
                .mark_ready(&**manager, &space, selection, caller)
                .await?
                .into(),
        ),
        AssignmentMethod::ClearReady {
            space,
            selection,
            draft,
        } => Body::ReviewMarks(
            manager
                .spaces
                .clear_ready(&**manager, &space, selection, draft)
                .await?,
        ),
        AssignmentMethod::MarkDone { space, done } => {
            // Its notice reaches the coordinator.
            ensure_tells(&manager.store.state(), &caller.space_id)?;
            let attacher = manager.spaces.attacher(&**manager, caller).await;
            Body::Completion(
                manager
                    .spaces
                    .mark_space_done(&**manager, &space, done, &attacher)
                    .await?,
            )
        }
    }))
}

impl Checked for AssignmentMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::MarkDone { done, .. } => Some(TargetCheck::Completion(CompletionEvent::Mark {
                cleanup: done.cleanup,
            })),
            Self::DiscardStoppedAgent { .. } => Some(TargetCheck::Space),
            Self::UndoDone { .. } => Some(TargetCheck::Completion(CompletionEvent::Undo)),
            Self::ClearReady { .. } => Some(TargetCheck::MarkedSpace),
            Self::MarkReady { .. } => Some(TargetCheck::ReadySpace),
            Self::ChangeStoppedPermissions { .. } => None,
        }
    }
}

impl Scoped for AssignmentMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            AssignmentMethod::MarkDone { space, .. }
            | AssignmentMethod::UndoDone { space }
            | AssignmentMethod::MarkReady { space, .. }
            | AssignmentMethod::ClearReady { space, .. } => Some(space),
            AssignmentMethod::DiscardStoppedAgent { space, .. } => Some(space),
            // Every agent and launch is checked before the handler changes
            // any.
            AssignmentMethod::ChangeStoppedPermissions {
                agents, launches, ..
            } => {
                // A launch waiting for a failed setup or a failed launch is
                // a space's restore, as a stopped agent is.
                for agent in agents {
                    confine_target(manager, caller, &mut agent.workspace, Need::Below).await?;
                }
                for space in launches {
                    confine_target(manager, caller, space, Need::Below).await?;
                }
                None
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            AssignmentMethod::MarkDone { .. }
            | AssignmentMethod::UndoDone { .. }
            | AssignmentMethod::MarkReady { .. }
            | AssignmentMethod::ClearReady { .. }
            | AssignmentMethod::ChangeStoppedPermissions { .. } => Need::Control,
            AssignmentMethod::DiscardStoppedAgent { .. } => Need::Below,
        }
    }
}
