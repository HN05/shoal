use shoal_daemon_base::callers::reach::Question;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Need, Reading, Scoped, confine_target},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, FileMethod, Target};
use shoal_protocol::approvals::OutsideReach;
use shoal_protocol::space_names::SpaceSelector;
use shoal_spaces::workspace_files::{FilesOf, Origin, Received};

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
            let target = Some(Target::Space(&space));
            (manager.spaces)
                .check_target(&**manager, Some(TargetCheck::Space), target, caller)
                .await?;
            (manager.spaces)
                .add_files_anywhere(&**manager, &space, files, caller)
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
                origin: Origin::Copied { source, record },
                title,
                attached_by,
            };
            return receive(manager, received);
        }
        FileMethod::UploadFile {
            space,
            name,
            bytes,
            title,
            source,
        } => {
            let received = Received {
                space,
                name,
                bytes,
                origin: Origin::Uploaded(source),
                title,
                attached_by: manager.spaces.attacher(&**manager, caller).await,
            };
            return receive(manager, received);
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
            ensure!(
                names.is_empty() && ids.is_empty(),
                "name the space whose files to delete by name"
            );
            manager.spaces.remove_idle_files(&**manager).await
        }
    };
    Ok(Answer::pages(files, Body::AttachedFiles))
}

fn receive(manager: &Arc<Manager>, received: Received) -> Result<Answer> {
    received.check_size()?;
    let manager = manager.clone();
    Ok(Answer::connection(
        move |stream, request_id, guard| async move {
            manager
                .spaces
                .receive_attached_file(&*manager, stream, request_id, received, guard)
                .await
        },
    ))
}

impl Checked for FileMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::ListFiles { .. }
            | Self::ReadFile { .. }
            | Self::FileRecord { .. }
            | Self::AddFilesFrom { .. }
            | Self::ReceiveFile { .. }
            | Self::UploadFile { .. } => Some(TargetCheck::Space),
            Self::RemoveFiles { .. } | Self::FetchedDirectory { .. } | Self::AddFiles { .. } => {
                None
            }
        }
    }
}

impl Scoped for FileMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        let question = self.need().question();
        match self {
            FileMethod::AddFiles { space, .. } => {
                let reached = (manager.coordination)
                    .reached_space(manager, caller, space, Need::Control)
                    .await?;
                *space = SpaceSelector::id(&reached);
                Ok(None)
            }
            FileMethod::UploadFile { space, .. } => Ok(Some(space)),
            FileMethod::AddFilesFrom { space, to, .. } => {
                let reached = (manager.coordination)
                    .reached_space(manager, caller, to, Need::Control)
                    .await;
                let read = match narrow_files(manager, caller, space, Question::Read).await {
                    Ok(Some(source)) => {
                        confine_target(manager, caller, source, Need::Read(Reading::Only)).await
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
            } => narrow_files(manager, caller, space, question).await,
            FileMethod::RemoveFiles { space: None, .. } => bail!(
                "workspace processes can delete only the files of their own space and those below it"
            ),
        }
    }

    fn need(&self) -> Need {
        match self {
            FileMethod::ListFiles { .. }
            | FileMethod::ReadFile { .. }
            | FileMethod::FileRecord { .. } => Need::Read(Reading::Only),
            FileMethod::FetchedDirectory { .. } => Need::Read(Reading::Recording),
            FileMethod::AddFiles { .. }
            | FileMethod::AddFilesFrom { .. }
            | FileMethod::ReceiveFile { .. }
            | FileMethod::UploadFile { .. }
            | FileMethod::RemoveFiles { .. } => Need::Control,
        }
    }
}

async fn narrow_files<'a>(
    manager: &Manager,
    caller: &Caller,
    space: &'a mut SpaceSelector,
    question: Question,
) -> Result<Option<&'a mut SpaceSelector>> {
    if manager.spaces.space(space).await.is_ok() {
        return Ok(Some(space));
    }
    narrow_to_removed(manager, caller, space, question).await?;
    Ok(None)
}

async fn narrow_to_removed(
    manager: &Manager,
    caller: &Caller,
    workspace: &mut SpaceSelector,
    question: Question,
) -> Result<()> {
    let (space, above) = manager.spaces.file_space(workspace).await?;
    let refusal = crate::daemon::scope::unreached(&space.id);
    (manager.coordination)
        .ensure_reaches_named(manager, caller, &above, refusal, question)
        .await?;
    *workspace = SpaceSelector::id(&space.id);
    Ok(())
}

#[cfg(test)]
mod tests;
