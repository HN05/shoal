use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;
use shoal_ids::{
    repository_ids::RepositoryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::directory::{HubView, UnfinishedBranch},
    space_names::SpaceName,
};
use shoal_refs::{BranchName, CommitId};

use crate::{Spaces, git, model::Repository};

#[derive(Debug, Clone)]
pub(super) struct Unfinished {
    pub(super) id: SpaceId,
    pub(super) number: SpaceNumber,
    pub(super) name: SpaceName,
    pub(super) branch: UnfinishedBranch,
}

pub(super) struct Own {
    pub(super) workspace: Unfinished,
    pub(super) repository: RepositoryId,
}

pub(super) struct Listed {
    workspace: Unfinished,
    origin: shoal_protocol::repository::OriginKey,
}

pub(super) struct Side {
    pub(super) workspace: Unfinished,
    pub(super) head: CommitId,
    pub(super) here: bool,
}

pub(super) struct Pair<'a> {
    pub(super) side: &'a Side,
    pub(super) other: &'a Side,
}

impl Spaces {
    pub(super) async fn unfinished_workspaces(&self) -> Result<Vec<Own>> {
        Ok((self.unfinished_records().await?.into_iter())
            .map(|(workspace, branch)| Own {
                repository: workspace.repository_id().clone(),
                workspace: Unfinished {
                    id: workspace.id,
                    number: workspace.number,
                    name: workspace.name,
                    branch,
                },
            })
            .collect())
    }
}

pub(super) fn listed(view: Option<HubView>) -> Vec<Listed> {
    let Some(view) = view else {
        return Vec::new();
    };
    (view.directory.spaces.into_iter())
        .filter_map(|listed| {
            let space = listed.space;
            let origin = space.repository?.origin?;
            Some(Listed {
                origin,
                workspace: Unfinished {
                    id: space.id,
                    number: space.number,
                    name: space.name,
                    branch: *space.unfinished?,
                },
            })
        })
        .collect()
}

pub(super) async fn with_heads(
    repository: &Repository,
    path: &Path,
    own: Vec<Own>,
    elsewhere: &[Listed],
) -> Result<Vec<Side>> {
    let lookup = git::default_branch::DefaultBranchLookup::Cached;
    let default = git::default_branch::resolve(&repository.path, lookup).await?;
    let default = git::resolve_commit(path, &git::local_ref(&default), git::run_isolated).await?;
    let origin = match elsewhere.is_empty() {
        true => None,
        false => repository.origin_key(),
    };
    let here = own.into_iter().map(|own| (own.workspace, true));
    let there = (elsewhere.iter())
        .filter(|listed| origin.as_ref() == Some(&listed.origin))
        .map(|listed| (listed.workspace.clone(), false));
    let mut sides = Vec::new();
    for (workspace, here) in here.chain(there) {
        let Some(head) = branch_head(path, &workspace.branch.branch, here).await else {
            continue;
        };
        if !git::status::merged_into(path, head.as_str(), default.as_str()).await? {
            sides.push(Side {
                workspace,
                head,
                here,
            });
        }
    }
    Ok(sides)
}

async fn branch_head(path: &Path, branch: &BranchName, here: bool) -> Option<CommitId> {
    let reference = match here {
        true => git::local_ref(branch),
        false => git::remote_ref("origin", branch.as_str()),
    };
    git::resolve_commit(path, &reference, git::run_isolated)
        .await
        .ok()
}

pub(super) struct Bases(HashMap<SpaceId, SpaceId>);

impl Bases {
    pub(super) fn of(own: &[Own], elsewhere: &[Listed]) -> Self {
        let workspaces = (own.iter().map(|own| &own.workspace))
            .chain(elsewhere.iter().map(|listed| &listed.workspace));
        let edges = workspaces.flat_map(|workspace| {
            let stack = &workspace.branch.stack;
            let above = std::iter::once(&workspace.id).chain(stack.iter());
            above
                .zip(stack.iter())
                .map(|(id, base)| (id.clone(), base.clone()))
        });
        Self(edges.collect())
    }

    fn stacked(&self, one: &SpaceId, other: &SpaceId) -> bool {
        self.builds_on(one, other) || self.builds_on(other, one)
    }

    fn builds_on(&self, id: &SpaceId, base: &SpaceId) -> bool {
        let mut below = self.0.get(id);
        // A stack has no more levels than workspaces, which bounds a cycle.
        for _ in 0..=self.0.len() {
            match below {
                Some(next) if next == base => return true,
                Some(next) => below = self.0.get(next),
                None => return false,
            }
        }
        false
    }
}

pub(super) fn pairs<'a>(sides: &'a [Side], bases: &'a Bases) -> Vec<Pair<'a>> {
    let here = sides.iter().filter(|side| side.here);
    here.flat_map(|side| {
        (sides.iter())
            .filter(move |other| {
                let (one, other) = (&side.workspace.id, &other.workspace.id);
                one != other && !bases.stacked(one, other)
            })
            .map(move |other| Pair { side, other })
    })
    .collect()
}

pub(super) async fn built_on_each_other(path: &Path, pair: &Pair<'_>) -> Result<bool> {
    let (one, other) = (pair.side.head.as_str(), pair.other.head.as_str());
    Ok(
        git::is_ancestor(path, one, other, git::isolated_command).await?
            || git::is_ancestor(path, other, one, git::isolated_command).await?,
    )
}

/// The order does not depend on which side runs here, so both sides of a pair
/// of this machine's workspaces share one trial merge.
pub(super) fn merge_key(pair: &Pair<'_>) -> (CommitId, CommitId) {
    let (one, other) = (pair.side.head.clone(), pair.other.head.clone());
    match one.as_str() <= other.as_str() {
        true => (one, other),
        false => (other, one),
    }
}

#[cfg(test)]
mod tests;
