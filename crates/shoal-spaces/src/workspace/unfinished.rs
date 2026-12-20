//! The branches of this machine's workspaces whose work is not done, which
//! [conflicts between spaces](../../../../docs/design/git.md#conflicts-between-spaces)
//! checks against each other.
use shoal_store::State;

use anyhow::Result;
use shoal_forge_types::items::link::LinkKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{hub::directory::UnfinishedBranch, state::WorkspaceState, time::UnixTime};

use crate::{Spaces, model::Workspace};

impl Spaces {
    /// Each ready workspace of this machine with a branch and no recorded
    /// completion, with that branch as other machines read it.
    pub(crate) async fn unfinished_records(&self) -> Result<Vec<(Workspace, UnfinishedBranch)>> {
        let workspaces = self.list_workspaces().await?;
        let state = self.store.state();
        Ok((workspaces.into_iter())
            .filter_map(|workspace| {
                let branch = unfinished_branch(&state, &workspace)?;
                Some((workspace, branch))
            })
            .collect())
    }
}

/// The branch of `workspace` while it is ready and its work is not done,
/// with the stack below it, its PR and when it started, as `state` records
/// them; none for a workspace at a commit.
pub fn unfinished_branch(state: &State, workspace: &Workspace) -> Option<UnfinishedBranch> {
    if workspace.done() || workspace.repository.worktree.state != WorkspaceState::Ready {
        return None;
    }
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
        stack: stack(state, &workspace.id),
        pr,
        started_at: started_at(state, &workspace.id).unwrap_or_default(),
    })
}

/// When the workspace `id` was created.
fn started_at(state: &State, id: &SpaceId) -> Option<UnixTime> {
    let workspace = shoal_store::spaces::workspace_row(state, id)?;
    let space = shoal_store::spaces::worker(state, workspace)?;
    Some(space.record.created_at)
}

/// The spaces the workspace `id` builds on, nearest first, done or not.
fn stack(state: &State, id: &SpaceId) -> Vec<SpaceId> {
    let mut stack: Vec<SpaceId> = Vec::new();
    let mut below = super::stack::base_writer(state, id);
    while let Some(base) = below.filter(|base| base != id && !stack.contains(base)) {
        below = super::stack::base_writer(state, &base);
        stack.push(base);
    }
    stack
}

#[cfg(test)]
mod tests;
