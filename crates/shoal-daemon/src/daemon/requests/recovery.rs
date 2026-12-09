//! The daemon's answers to [`RecoveryMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::Question;
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{self, Body, RecoveryMethod, SavedPiece};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: RecoveryMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        RecoveryMethod::Checkpoint { workspace, name } => Body::Checkpoint(
            manager
                .spaces
                .take_checkpoint(&**manager, &workspace, name)
                .await?,
        ),
        RecoveryMethod::Checkpoints { workspace, after } => {
            Body::Checkpoints(manager.spaces.checkpoints(&workspace, after).await?)
        }
        RecoveryMethod::RestoreCheckpoint {
            workspace,
            checkpoint,
        } => Body::RestoredCheckpoint(
            manager
                .spaces
                .restore_checkpoint(&**manager, &workspace, checkpoint, caller)
                .await?,
        ),
        RecoveryMethod::Saved { space } => {
            let saved = manager.agents.saved_work(&**manager, &space).await;
            return Ok(Answer::pages(pieces(saved), Body::SavedPieces));
        }
        RecoveryMethod::ClaimSaved {
            space,
            execution,
            claimant,
        } => {
            let claimed = (manager.agents)
                .claim_saved(&**manager, &space, &execution, claimant)
                .await;
            return Ok(Answer::pages(pieces(claimed), Body::SavedPieces));
        }
        RecoveryMethod::ReleaseSaved { space, executions } => {
            (manager.agents)
                .release_saved(&**manager, &space, &executions)
                .await?;
            Body::Ok
        }
        RecoveryMethod::TakeCommands { space, executions } => {
            let commands = (manager.agents)
                .take_stopped_commands(&**manager, &space, &executions)
                .await;
            return Ok(Answer::pages(pieces(commands), Body::SavedPieces));
        }
        RecoveryMethod::SavedSummaries => {
            let summaries = manager.agents.saved_summaries(&**manager, caller).await;
            return Ok(Answer::pages(summaries, Body::SavedSummaries));
        }
        RecoveryMethod::Reconcile { workspace, options } => Body::Reconciled(
            manager
                .spaces
                .reconcile_workspaces(&**manager, workspace.as_ref(), options)
                .await?,
        ),
    }))
}

/// `saved` as pieces of its JSON, each fitting a frame.
fn pieces(saved: Result<impl serde::Serialize>) -> Result<Vec<SavedPiece>> {
    let json = serde_json::to_string(&saved?)?;
    Ok(protocol::text_pieces(&json)
        .into_iter()
        .map(SavedPiece)
        .collect())
}

impl Checked for RecoveryMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::Checkpoints { .. }
            | Self::Saved { .. }
            | Self::ClaimSaved { .. }
            | Self::ReleaseSaved { .. }
            | Self::TakeCommands { .. } => Some(TargetCheck::Space),
            Self::Checkpoint { .. } => Some(TargetCheck::CheckpointedWorkspace),
            Self::RestoreCheckpoint { .. } | Self::Reconcile { .. } => Some(TargetCheck::Workspace),
            Self::SavedSummaries => None,
        }
    }
}

/// Repairing workspaces is the `admin` permission's.
impl Scoped for RecoveryMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        if let RecoveryMethod::Reconcile { workspace, .. } = self {
            manager
                .coordination
                .ensure_selected_reached(manager, caller, workspace.as_mut(), Question::Control)
                .await?;
            let repository = match workspace {
                Some(workspace) => {
                    manager
                        .coordination
                        .space_repository(manager, workspace)
                        .await?
                }
                None => None,
            };
            manager
                .coordination
                .administer(manager, caller, self, repository)
                .await?;
        }
        Ok(match self {
            RecoveryMethod::Checkpoint { workspace, .. }
            | RecoveryMethod::Checkpoints { workspace, .. }
            | RecoveryMethod::RestoreCheckpoint { workspace, .. }
            | RecoveryMethod::Saved { space: workspace } => Some(workspace),
            // The steps of a resume, which restores the agents of the spaces
            // below the caller's as `ResumeAgent` does: claiming a space's own
            // stopped agent would let its start discard it past the check
            // `DiscardStoppedAgent` makes.
            RecoveryMethod::ClaimSaved { space, .. }
            | RecoveryMethod::ReleaseSaved { space, .. }
            | RecoveryMethod::TakeCommands { space, .. } => Some(
                (manager.coordination)
                    .stopped_below(manager, caller, space)
                    .await?,
            ),
            RecoveryMethod::Reconcile { workspace, .. } => workspace.as_mut(),
            RecoveryMethod::SavedSummaries => None,
        })
    }

    fn question(&self) -> Question {
        match self {
            RecoveryMethod::Checkpoints { .. } => Question::Read,
            RecoveryMethod::Checkpoint { .. }
            | RecoveryMethod::RestoreCheckpoint { .. }
            | RecoveryMethod::Saved { .. }
            | RecoveryMethod::ClaimSaved { .. }
            | RecoveryMethod::ReleaseSaved { .. }
            | RecoveryMethod::TakeCommands { .. }
            | RecoveryMethod::SavedSummaries
            | RecoveryMethod::Reconcile { .. } => Question::Control,
        }
    }
}

#[cfg(test)]
mod tests;
