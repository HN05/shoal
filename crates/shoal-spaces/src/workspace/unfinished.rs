//! See [conflicts between
//! spaces](../../../../docs/design/git.md#conflicts-between-spaces).
use shoal_store::State;

use anyhow::Result;
use shoal_forge_types::items::link::LinkKind;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{hub::directory::UnfinishedBranch, state::WorkspaceState, time::UnixTime};

use crate::{Spaces, model::Workspace};

impl Spaces {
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

fn started_at(state: &State, id: &SpaceId) -> Option<UnixTime> {
    let workspace = shoal_store::spaces::workspace_row(state, id)?;
    let space = shoal_store::spaces::worker(state, workspace)?;
    Some(space.record.created_at)
}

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
