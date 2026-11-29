//! The unfinished branches the check pairs: this machine's workspaces and
//! the other machines' that the hub lists, each at its head.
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

/// An unfinished workspace before the check reads its head.
#[derive(Debug, Clone)]
pub(super) struct Unfinished {
    pub(super) id: SpaceId,
    pub(super) number: SpaceNumber,
    pub(super) name: SpaceName,
    pub(super) branch: UnfinishedBranch,
}

/// An unfinished workspace of this machine, in `repository`.
pub(super) struct Own {
    pub(super) workspace: Unfinished,
    pub(super) repository: RepositoryId,
}

/// Another machine's unfinished workspace, in the repository whose origin
/// has the key `origin`.
pub(super) struct Listed {
    workspace: Unfinished,
    origin: String,
}

/// An unfinished workspace at its branch's head: this machine's local
/// branch, or another machine's pushed one. `here` says it runs on this
/// machine, which reports to it.
pub(super) struct Side {
    pub(super) workspace: Unfinished,
    pub(super) head: CommitId,
    pub(super) here: bool,
}

/// Two sides the check merges: `side`, which runs here and hears what the
/// check finds, and `other`. `default` is the default branch's head, from
/// which each branch's changed files count.
pub(super) struct Pair<'a> {
    pub(super) side: &'a Side,
    pub(super) other: &'a Side,
    pub(super) default: &'a CommitId,
}

impl Spaces {
    /// This machine's unfinished workspaces.
    pub(super) async fn unfinished_workspaces(&self) -> Result<Vec<Own>> {
        Ok((self.unfinished_records().await?.into_iter())
            .map(|(workspace, branch)| Own {
                repository: workspace.repository().clone(),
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

/// The other machines' unfinished workspaces in `view`.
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

/// The default branch's head in `repository`, and the sides of `own` and
/// of those of `elsewhere` in the same repository whose branch has commits
/// the default branch lacks. Another machine's side needs its branch
/// pushed, and this machine's its local branch. Each read runs in `path`,
/// the repository's common Git directory.
pub(super) async fn with_heads(
    repository: &Repository,
    path: &Path,
    own: Vec<Own>,
    elsewhere: &[Listed],
) -> Result<(CommitId, Vec<Side>)> {
    let lookup = git::default_branch::DefaultBranchLookup::Cached;
    let default = git::default_branch::resolve(&repository.path, lookup).await?;
    let default = git::resolve_commit(path, &git::local_ref(&default), git::run_isolated).await?;
    let origin = match elsewhere.is_empty() {
        true => None,
        false => crate::repository::identity(&repository.source).await?,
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
    Ok((default, sides))
}

/// The head of `branch` in the repository at `path`: the local branch of a
/// workspace `here`, else the pushed one; none when it is missing.
async fn branch_head(path: &Path, branch: &BranchName, here: bool) -> Option<CommitId> {
    let reference = match here {
        true => git::local_ref(branch),
        false => git::remote_ref("origin", branch.as_str()),
    };
    git::resolve_commit(path, &reference, git::run_isolated)
        .await
        .ok()
}

/// Each side here paired with each other side, leaving out a pair where
/// one records the other as its base, which cannot conflict that way.
pub(super) fn pairs<'a>(default: &'a CommitId, sides: &'a [Side]) -> Vec<Pair<'a>> {
    let here = sides.iter().filter(|side| side.here);
    here.flat_map(|side| {
        (sides.iter())
            .filter(move |other| other.workspace.id != side.workspace.id && !based(side, other))
            .map(move |other| Pair {
                side,
                other,
                default,
            })
    })
    .collect()
}

fn based(one: &Side, other: &Side) -> bool {
    let (one, other) = (&one.workspace, &other.workspace);
    one.branch.base.as_ref() == Some(&other.id) || other.branch.base.as_ref() == Some(&one.id)
}

/// Whether one head of `pair` is in the other's history, so that branch
/// builds on the other.
pub(super) async fn built_on_each_other(path: &Path, pair: &Pair<'_>) -> Result<bool> {
    let (one, other) = (pair.side.head.as_str(), pair.other.head.as_str());
    Ok(
        git::is_ancestor(path, one, other, git::isolated_command).await?
            || git::is_ancestor(path, other, one, git::isolated_command).await?,
    )
}

/// The pair's heads in an order that does not depend on which side runs
/// here, so both sides of a pair of this machine's workspaces share one
/// trial merge.
pub(super) fn merge_key(pair: &Pair<'_>) -> (CommitId, CommitId) {
    let (one, other) = (pair.side.head.clone(), pair.other.head.clone());
    match one.as_str() <= other.as_str() {
        true => (one, other),
        false => (other, one),
    }
}
