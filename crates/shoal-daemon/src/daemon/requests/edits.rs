//! The daemon's answers to [`EditMethod`] requests, who may send them, and
//! what each requires of the space it acts on.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::reach::{Need, Reading};

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, EditMethod};
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: EditMethod,
    caller: &Caller,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        EditMethod::RecordEdit { edit } => Body::RecordedToolEdit(
            manager
                .coordination
                .record_tool_edit(&**manager, caller, edit)
                .await?,
        ),
        EditMethod::CheckWrites { paths } => Body::CheckedWrites(
            (manager.coordination)
                .check_writes(&**manager, caller, paths)
                .await?,
        ),
        EditMethod::ListEdits { filter } => {
            let listed = manager.coordination.edits(&**manager, caller, filter).await;
            return Ok(Answer::pages(listed, Body::Edits));
        }
        EditMethod::EditDiffs { filter } => {
            let listed = manager
                .coordination
                .edit_diffs(&**manager, caller, filter)
                .await;
            return Ok(Answer::pages(listed, Body::EditDiffs));
        }
        EditMethod::ClaimEdits {
            space,
            edits,
            thread,
        } => {
            let claimed = manager.coordination.claim_edits(
                &**manager,
                caller,
                space.as_ref(),
                &edits,
                thread,
            );
            Body::Edits(claimed.await?)
        }
        EditMethod::ReportEdits { paths } => {
            manager
                .coordination
                .report_edits(&**manager, caller, paths)
                .await?;
            Body::Ok
        }
        EditMethod::UnclaimEdits { space, edits } => {
            let unclaimed =
                manager
                    .coordination
                    .unclaim_edits(&**manager, caller, space.as_ref(), &edits);
            Body::Edits(unclaimed.await?)
        }
    }))
}

impl Checked for EditMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::ClaimEdits { .. } | Self::UnclaimEdits { .. } => Some(TargetCheck::Space),
            Self::RecordEdit { .. }
            | Self::CheckWrites { .. }
            | Self::ListEdits { .. }
            | Self::EditDiffs { .. }
            | Self::ReportEdits { .. } => None,
        }
    }
}

impl Scoped for EditMethod {
    /// A hook records the edits of its own space's agent. A reading of
    /// a space, and a bare number, name the caller's own space by default;
    /// a thread's reading checks the caller reads the thread, and a full
    /// edit number its space, as they are answered.
    async fn scope(
        &mut self,
        _manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            EditMethod::RecordEdit { .. }
            | EditMethod::CheckWrites { .. }
            | EditMethod::ReportEdits { .. } => None,
            EditMethod::ListEdits { filter } | EditMethod::EditDiffs { filter } => {
                match filter.thread {
                    Some(_) => None,
                    None => Some(caller.own_by_default(&mut filter.space)),
                }
            }
            EditMethod::ClaimEdits { space, .. } | EditMethod::UnclaimEdits { space, .. } => {
                Some(caller.own_by_default(space))
            }
        })
    }

    fn need(&self) -> Need {
        match self {
            EditMethod::ListEdits { .. } | EditMethod::EditDiffs { .. } => {
                Need::Read(Reading::Only)
            }
            EditMethod::RecordEdit { .. }
            | EditMethod::CheckWrites { .. }
            | EditMethod::ClaimEdits { .. }
            | EditMethod::ReportEdits { .. }
            | EditMethod::UnclaimEdits { .. } => Need::Control,
        }
    }
}

#[cfg(test)]
mod tests;
