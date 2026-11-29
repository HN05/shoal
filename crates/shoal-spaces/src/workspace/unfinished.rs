//! The branches of this machine's workspaces whose work is not done, which
//! [conflicts between spaces](../../../../docs/design/git.md#conflicts-between-spaces)
//! checks against each other.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;
use shoal_forge_types::items::link::LinkKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{hub::directory::UnfinishedBranch, state::WorkspaceState, time::UnixTime};

use crate::{Spaces, model::Workspace};

impl Spaces {
    /// The branch of each of this machine's workspaces whose work is not
    /// done, which the hub's directory carries to the other machines.
    pub async fn unfinished_branches(&self) -> Result<HashMap<SpaceId, UnfinishedBranch>> {
        Ok((self.unfinished_records().await?.into_iter())
            .map(|(workspace, unfinished)| (workspace.id, unfinished))
            .collect())
    }

    /// Each ready workspace of this machine with a branch and no recorded
    /// completion, with that branch as other machines read it.
    pub(crate) async fn unfinished_records(&self) -> Result<Vec<(Workspace, UnfinishedBranch)>> {
        let workspaces = self.list_workspaces().await?;
        let started = self.store.read(started_at).await?;
        Ok((workspaces.into_iter())
            .filter(|workspace| {
                !workspace.done() && workspace.worktree.state == WorkspaceState::Ready
            })
            .filter_map(|workspace| {
                let branch = unfinished_branch(&workspace, &started)?;
                Some((workspace, branch))
            })
            .collect())
    }
}

/// When each workspace was created.
fn started_at(db: &Connection) -> Result<HashMap<SpaceId, UnixTime>> {
    let mut statement =
        db.prepare("SELECT spaces.id, spaces.created_at FROM spaces JOIN workspaces USING(id)")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The branch of `workspace`, with its base, its PR and when it started;
/// none for a workspace at a commit.
fn unfinished_branch(
    workspace: &Workspace,
    started: &HashMap<SpaceId, UnixTime>,
) -> Option<UnfinishedBranch> {
    let links = &workspace.links;
    let pr = (links.prs.iter())
        .chain(
            links
                .opened
                .iter()
                .filter(|item| item.kind() == LinkKind::Pr),
        )
        .next()
        .map(|item| item.url.to_string());
    Some(UnfinishedBranch {
        branch: workspace.branch()?.clone(),
        base: workspace
            .worktree
            .base_workspace
            .as_ref()
            .map(|base| base.id.clone()),
        pr,
        started_at: started.get(&workspace.id).copied().unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests;
