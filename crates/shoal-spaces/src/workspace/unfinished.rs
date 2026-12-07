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
        let started = self.store.read(|db| started_at(db)).await?;
        let bases = Bases::of(&workspaces);
        Ok((workspaces.into_iter())
            .filter(|workspace| {
                !workspace.done() && workspace.repository.worktree.state == WorkspaceState::Ready
            })
            .filter_map(|workspace| {
                let branch = unfinished_branch(&workspace, &started, &bases)?;
                Some((workspace, branch))
            })
            .collect())
    }
}

/// When each workspace was created.
fn started_at(db: &Connection) -> Result<HashMap<SpaceId, UnixTime>> {
    let mut statement =
        db.prepare("SELECT spaces.id, spaces.record FROM spaces JOIN workspaces USING(id)")?;
    let rows = statement.query_map([], |row| {
        let created_at = shoal_store::space_records::stored(row, "record")?.created_at;
        Ok((row.get(0)?, created_at))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The base each of this machine's workspaces records, done or not.
struct Bases(HashMap<SpaceId, SpaceId>);

impl Bases {
    fn of(workspaces: &[Workspace]) -> Self {
        let based = workspaces.iter().filter_map(|workspace| {
            let base = workspace.repository.worktree.base_workspace.as_ref()?;
            Some((workspace.id.clone(), base.id.clone()))
        });
        Self(based.collect())
    }

    /// The workspaces `id` builds on, nearest first.
    fn stack(&self, id: &SpaceId) -> Vec<SpaceId> {
        let mut stack: Vec<SpaceId> = Vec::new();
        let mut below = self.0.get(id);
        while let Some(base) = below.filter(|base| *base != id && !stack.contains(base)) {
            stack.push(base.clone());
            below = self.0.get(base);
        }
        stack
    }
}

/// The branch of `workspace`, with the stack below it, its PR and when it
/// started; none for a workspace at a commit.
fn unfinished_branch(
    workspace: &Workspace,
    started: &HashMap<SpaceId, UnixTime>,
    bases: &Bases,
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
        stack: bases.stack(&workspace.id),
        pr,
        started_at: started.get(&workspace.id).copied().unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests;
