//! The daemon's answers to [`FileMethod`] requests, who may send them, and what
//! each requires of the space it acts on.
use shoal_daemon_base::callers::reach::Question;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Need, Scoped, confine_target},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, FileMethod};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::space_names::SpaceSelector;
use shoal_spaces::workspace_files::{FilesOf, Received};

/// Every answer but a file's bytes lists files, which no limit keeps to one
/// frame, so each is sent in pages; the bytes come in frames as the copy
/// is read.
pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: FileMethod,
    caller: &Caller,
) -> Result<Answer> {
    let files = match method {
        FileMethod::ListFiles { space } => manager.spaces.attached_files(&space).await,
        FileMethod::FetchedDirectory { space } => {
            let directory = manager
                .spaces
                .fetched_directory(&**manager, caller, &space)
                .await?;
            return Ok(Answer::Body(Body::FetchedDirectory(directory)));
        }
        FileMethod::ReadFile { space, id } => {
            let copy = manager.spaces.open_attached_file(&space, id).await?;
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    manager
                        .spaces
                        .stream_attached_file(stream, request_id, copy, guard)
                        .await
                },
            ));
        }
        FileMethod::AddFiles { space, files } => {
            let attacher = manager.spaces.attacher(&**manager, caller).await;
            manager
                .spaces
                .add_attached_files(&**manager, &space, files, &attacher)
                .await
        }
        FileMethod::FileRecord { space, id } => manager
            .spaces
            .attached_file(&space, id)
            .await
            .map(|file| vec![file]),
        FileMethod::AddFilesFrom {
            space,
            to,
            names,
            ids,
        } => {
            let attacher = manager.spaces.attacher(&**manager, caller).await;
            let from = FilesOf {
                space: &space,
                names: &names,
                ids: &ids,
            };
            manager
                .spaces
                .add_files_from(&**manager, from, &to, &attacher)
                .await
        }
        FileMethod::ReceiveFile {
            space,
            name,
            bytes,
            source,
            record,
            title,
            attached_by,
        } => {
            let received = Received {
                space,
                name,
                bytes,
                source,
                record,
                title,
                attached_by,
            };
            let manager = manager.clone();
            return Ok(Answer::connection(
                move |stream, request_id, guard| async move {
                    manager
                        .spaces
                        .receive_attached_file(&*manager, stream, request_id, received, guard)
                        .await
                },
            ));
        }
        FileMethod::RemoveFiles {
            space: Some(space),
            names,
            ids,
        } => {
            manager
                .spaces
                .remove_attached_files(&**manager, &space, names, ids)
                .await
        }
        FileMethod::RemoveFiles {
            space: None,
            names,
            ids,
        } => {
            // Names and records belong to one space's files.
            ensure!(
                names.is_empty() && ids.is_empty(),
                "name the workspace or chat whose files to delete by name"
            );
            manager.spaces.remove_idle_files(&**manager).await
        }
    };
    Ok(Answer::pages(files, Body::AttachedFiles))
}

impl Checked for FileMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::ListFiles { .. }
            | Self::ReadFile { .. }
            | Self::FileRecord { .. }
            | Self::AddFiles { .. }
            | Self::AddFilesFrom { .. }
            | Self::ReceiveFile { .. } => Some(TargetCheck::Space),
            Self::RemoveFiles { .. } | Self::FetchedDirectory { .. } => None,
        }
    }
}

impl Scoped for FileMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        match self {
            FileMethod::AddFiles { space, .. } => Ok(Some(space)),
            // The space that takes the files may run on another machine. It
            // and the source are refused together, so that the command asks
            // to reach both at once.
            FileMethod::AddFilesFrom { space, to, .. } => {
                let reached = (manager.coordination)
                    .reached_space(manager, caller, to, Question::Control)
                    .await;
                // Only read, so a chat adds the files of the workspace it
                // runs in.
                let read = match narrow_files(manager, caller, space).await {
                    Ok(Some(source)) => {
                        confine_target(manager, caller, source, Need::READS_CONTROLLED).await
                    }
                    Ok(None) => Ok(()),
                    Err(error) => Err(error),
                };
                let id = OutsideReach::alongside(reached, [read])?;
                *to = SpaceSelector::id(&id);
                Ok(None)
            }
            FileMethod::ReceiveFile { .. } => {
                bail!("only the machine that keeps another space's files sends them here")
            }
            // It finds only the spaces the caller sees.
            FileMethod::FetchedDirectory { .. } => Ok(None),
            // A post's files reach whoever reads its thread, wherever they
            // are kept.
            FileMethod::ReadFile { id, .. } | FileMethod::FileRecord { id, .. }
                if manager
                    .coordination
                    .reads_posted_file(manager, caller, *id)
                    .await? =>
            {
                Ok(None)
            }
            FileMethod::ListFiles { space }
            | FileMethod::ReadFile { space, .. }
            | FileMethod::FileRecord { space, .. }
            | FileMethod::RemoveFiles {
                space: Some(space), ..
            } => narrow_files(manager, caller, space).await,
            FileMethod::RemoveFiles { space: None, .. } => bail!(
                "workspace processes can delete only the files of their own space and those below it"
            ),
        }
    }
}

/// The space whose files `space` names, for its scope check, or none once
/// it is narrowed to a removed space whose files the caller reaches.
async fn narrow_files<'a>(
    manager: &Manager,
    caller: &Caller,
    space: &'a mut SpaceSelector,
) -> Result<Option<&'a mut SpaceSelector>> {
    if manager.spaces.space(space).await.is_ok() {
        return Ok(Some(space));
    }
    narrow_to_removed(manager, caller, space).await?;
    Ok(None)
}

/// Point `workspace` at the removed space it names, whose results a
/// caller may reach when the space was below the caller's own or one below
/// it.
async fn narrow_to_removed(
    manager: &Manager,
    caller: &Caller,
    workspace: &mut SpaceSelector,
) -> Result<()> {
    let space = manager.spaces.file_space(workspace).await?;
    let below = match &space.parent_id {
        Some(parent) => {
            manager
                .coordination
                .reaches(manager, caller, parent, Question::Control)
                .await?
        }
        None => {
            let root = SpaceId::root();
            manager
                .coordination
                .reaches(manager, caller, &root, Question::Control)
                .await?
        }
    };
    if !below {
        // Reaching the space it was below reaches its results.
        let above = space.parent_id.clone().unwrap_or_else(SpaceId::root);
        let refusal = crate::daemon::scope::unreached(&space.id);
        let refused =
            manager
                .coordination
                .outside_scope(manager, caller, &above, refusal, Question::Control);
        return Err(refused.await?);
    }
    *workspace = SpaceSelector::id(&space.id);
    Ok(())
}

#[cfg(test)]
mod tests;
