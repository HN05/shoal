//! Agents' edits: the hunks Shoal records as the agents it runs edit
//! their worktrees, as `docs/design/coordination.md` describes them.
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_protocol::edits::{Edit, EditAuthor, EditKind, ToolEdit};

use crate::{git, model::Workspace, scope::Caller, state::WorkspaceState, time::UnixTime};
use records::{Made, NewEdit};

mod attribution;
pub mod baselines;
mod commands;
mod edit_reports;
mod edit_tools;
mod listing;
pub mod records;

impl Coordination {
    /// Record what `edit`, from a hook of the agent of `caller`'s space,
    /// says a tool call changed; the mixed edits it recorded, which the
    /// agent is asked about. A chat edits no files of its own, so
    /// nothing is recorded for one.
    pub async fn record_tool_edit(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        edit: ToolEdit,
    ) -> Result<Vec<Edit>> {
        let Some(workspace) = self.recording_workspace(daemon, caller).await? else {
            return Ok(Vec::new());
        };
        let _recording = self.gates.lock_edits(&workspace.id).await;
        let recorded = match edit {
            ToolEdit::Starts { call } => self.command_starts(&workspace, call).await?,
            ToolEdit::Ends { call } => self.command_ends(&workspace, call).await?,
            ToolEdit::Edited { path, hunks } => self.record_edit(&workspace, &path, hunks).await?,
        };
        if recorded.iter().any(|edit| edit.original.blob.is_some())
            && let Some(repository) = &workspace.repository_id
        {
            (self.keep_code_versions(daemon, repository, [workspace.id.clone()])).await;
        }
        Ok((recorded.into_iter())
            .filter(|edit| edit.author == EditAuthor::Mixed)
            .collect())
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
        Ok(workspace.filter(|workspace| {
            workspace.state == WorkspaceState::Ready && workspace.repository_id.is_some()
        }))
    }

    /// The snapshot `workspace`'s next edit is diffed against, unless a
    /// prune deleted it, which no ref keeps; the next command then takes a
    /// new one.
    async fn edit_base(&self, workspace: &Workspace) -> Result<Option<String>> {
        let id = workspace.id.clone();
        let Some(base) = (self.store)
            .read(move |tx| baselines::base(tx, &id))
            .await?
        else {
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
            space_name: workspace.name.clone(),
            repository_id: (workspace.repository_id.clone())
                .ok_or_else(|| anyhow::anyhow!("a workspace belongs to a repository"))?,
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
