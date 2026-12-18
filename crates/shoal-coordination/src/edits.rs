//! Agents' edits: the hunks Shoal records as the agents it runs edit
//! their worktrees, as `docs/design/coordination.md` describes them.
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::edits::{EditAuthor, EditKind, RecordedToolEdit, ToolEdit};

use crate::{git, model::Workspace, scope::Caller, state::WorkspaceState, time::UnixTime};
use records::{Made, NewEdit};

mod attribution;
pub mod baselines;
mod commands;
pub(crate) mod destination;
mod edit_reports;
mod edit_tools;
mod listing;
pub mod records;
mod switching;
mod told;

pub use switching::{current_local_thread, current_thread_number};
pub(crate) use told::ToldLeftOut;

impl Coordination {
    /// Record what `edit`, from a hook of the agent of `caller`'s space,
    /// says a tool call changed. The agent is asked about the mixed edits
    /// it recorded, and told what the snapshot after a command newly left
    /// out. A chat edits no files of its own, so nothing is recorded for
    /// one.
    pub async fn record_tool_edit(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        edit: ToolEdit,
    ) -> Result<RecordedToolEdit> {
        let Some(workspace) = self.recording_workspace(daemon, caller).await? else {
            return Ok(RecordedToolEdit::default());
        };
        let _recording = self.gates.lock_edits(&workspace.id).await;
        let (recorded, left_out) = match edit {
            ToolEdit::Starts { call } => (self.command_starts(&workspace, call).await?, None),
            ToolEdit::Ends { call } => {
                let (edits, left_out) = self.command_ends(daemon, caller, &workspace, call).await?;
                (edits, Some(left_out))
            }
            ToolEdit::Edited { path, hunks } => {
                let edits = self.record_edit(daemon, caller, &workspace, &path, hunks);
                (edits.await?, None)
            }
        };
        if recorded.iter().any(|edit| edit.original.blob.is_some()) {
            let repository = workspace.repository_id();
            (self.keep_code_versions(daemon, repository, [workspace.id.clone()])).await;
        }
        let state = self.store.state();
        let exists = |space: &SpaceId| shoal_store::spaces::exists(&state, space);
        Ok(RecordedToolEdit {
            mixed: (recorded.into_iter())
                .filter(|edit| edit.author == EditAuthor::Mixed)
                .collect(),
            left_out: left_out
                .map(|left_out| (self.told_left_out).untold(&workspace.id, left_out, exists))
                .unwrap_or_default(),
        })
    }

    /// The ready workspace of `caller`'s space, whose agent's edits
    /// Shoal records.
    async fn recording_workspace(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
    ) -> Result<Option<Workspace>> {
        let workspace = daemon
            .spaces()
            .find_space(&caller.space_id)
            .await?
            .and_then(|space| space.into_workspace().ok());
        Ok(workspace.filter(|workspace| workspace.state == WorkspaceState::Ready))
    }

    /// The snapshot `workspace`'s next edit is diffed against, unless a
    /// prune deleted it, which no ref keeps; the next command then takes a
    /// new one.
    async fn edit_base(&self, workspace: &Workspace) -> Result<Option<String>> {
        let Some(base) = baselines::base(&self.store.state(), &workspace.id) else {
            return Ok(None);
        };
        let kept = git::changes::exists(&workspace.path, &base).await?;
        Ok(kept.then_some(base))
    }

    /// Edits made in `workspace` now, at its HEAD.
    async fn made_in(&self, workspace: &Workspace) -> Result<Made> {
        let commit = (git::head_and_branch(&workspace.path).await)
            .ok()
            .map(|(commit, _)| commit);
        Ok(Made {
            space_id: workspace.id.clone(),
            repository_id: workspace.repository_id().clone(),
            commit,
            at: UnixTime::now(),
        })
    }
}

/// The edits of the files `changed`, each by `author` of its path: one
/// per hunk of a text file, one without hunks for another file, which is
/// never mixed, since nobody is asked about it.
fn new_edits(
    changed: Vec<git::changes::Changed>,
    author: impl Fn(&str) -> EditAuthor,
) -> Vec<NewEdit> {
    let mut edits = Vec::new();
    for file in changed {
        let author = author(&file.path);
        if file.kind != EditKind::Text {
            edits.push(NewEdit {
                author: match author {
                    EditAuthor::Mixed => EditAuthor::Agent,
                    author => author,
                },
                kind: file.kind,
                path: file.path,
                hunk: None,
                blob: None,
                size: Some(file.size),
            });
            continue;
        }
        edits.extend(file.hunks.into_iter().map(|hunk| NewEdit {
            author,
            kind: EditKind::Text,
            path: file.path.clone(),
            hunk: Some(hunk),
            blob: file.blob.clone(),
            size: None,
        }));
    }
    edits
}

#[cfg(test)]
mod tests;
