use anyhow::Result;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::model::{ContinuedFrom, Head, TakenOver};
use shoal_refs::{BranchName, CommitId};
use std::path::Path;

use crate::{
    git, log,
    model::{Checkpoint, RemovedSpace, Repository},
};

const KEPT_PACKAGE: &str = "Takeover package";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pushed {
    Missing,
    Same,
    Behind,
    Ahead,
    Diverged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Newer {
    Package,
    PushedBranch { keep_package: bool },
}

/// The pushed branch wins wherever it holds commits the package lacks, since a
/// push published them, so the next push neither conflicts with nor rewrites
/// them. The package's files apply only on its own HEAD.
pub(super) fn newer(pushed: Pushed, unsaved: bool) -> Newer {
    match pushed {
        Pushed::Missing | Pushed::Same | Pushed::Behind => Newer::Package,
        Pushed::Ahead => Newer::PushedBranch {
            keep_package: unsaved,
        },
        Pushed::Diverged => Newer::PushedBranch { keep_package: true },
    }
}

pub(super) struct NewerCopy {
    pub removed: RemovedSpace,
    pub kept_package: Option<Checkpoint>,
    pub taken_over: TakenOver,
}

impl NewerCopy {
    fn package(removed: RemovedSpace, from: ContinuedFrom) -> Self {
        let packaged_at = removed.removed_at;
        Self {
            removed,
            kept_package: None,
            taken_over: TakenOver { packaged_at, from },
        }
    }
}

/// Read and fetched before the takeover takes the repository's gates.
pub(super) enum PushedTip {
    NoBranch,
    Unread(String),
    Read(Option<CommitId>),
}

pub(super) async fn read_pushed(repo: Option<&Repository>, removed: &RemovedSpace) -> PushedTip {
    let (Some(repo), Some((branch, _))) = (repo, on_branch(removed)) else {
        return PushedTip::NoBranch;
    };
    match git::fetch::pushed_branch(&repo.path, &branch).await {
        Ok(tip) => PushedTip::Read(tip),
        Err(error) => {
            log!("could not read branch {branch} as pushed for a takeover: {error:#}");
            PushedTip::Unread(format!("{error:#}"))
        }
    }
}

/// A remote that could not be read leaves the package's. The caller holds the
/// repository's Git gate and the checkpoint gate, and fetched the package's
/// checkpoint and the pushed tip.
pub(super) async fn newer_copy(
    repo: Option<&Repository>,
    removed: RemovedSpace,
    pushed: PushedTip,
) -> Result<NewerCopy> {
    let (Some(repo), Some((branch, package))) = (repo, on_branch(&removed)) else {
        return Ok(NewerCopy::package(removed, ContinuedFrom::Package));
    };
    let tip = match pushed {
        PushedTip::NoBranch => return Ok(NewerCopy::package(removed, ContinuedFrom::Package)),
        PushedTip::Unread(error) => {
            let from = ContinuedFrom::Unchecked { error };
            return Ok(NewerCopy::package(removed, from));
        }
        PushedTip::Read(tip) => tip,
    };
    let standing = match &tip {
        Some(tip) => standing(&repo.path, tip, &package.head).await?,
        None => Pushed::Missing,
    };
    let unsaved = package.commit != package.head;
    match (newer(standing, unsaved), tip) {
        (Newer::PushedBranch { keep_package }, Some(tip)) => {
            let pushed = (branch, tip);
            continue_from_pushed(repo, removed, pushed, keep_package).await
        }
        _ => Ok(NewerCopy::package(removed, ContinuedFrom::Package)),
    }
}

fn on_branch(removed: &RemovedSpace) -> Option<(BranchName, Checkpoint)> {
    let kept = removed.worktree.as_deref()?;
    match &kept.head {
        Head::Branch(branch) => Some((branch.clone(), kept.checkpoint.clone())),
        Head::Commit(_) => None,
    }
}

async fn continue_from_pushed(
    repo: &Repository,
    mut removed: RemovedSpace,
    (branch, tip): (BranchName, CommitId),
    keep_package: bool,
) -> Result<NewerCopy> {
    let reference = git::checkpoint::reference(&tip);
    git::checkpoint::save(&repo.path, &reference, &tip).await?;
    let kept = removed.kept_worktree_mut()?;
    let package = kept.checkpoint.clone();
    kept.checkpoint = at_pushed(&package, &tip);
    let kept_package = keep_package.then(|| Checkpoint {
        name: Some(KEPT_PACKAGE.to_owned()),
        ..package
    });
    let packaged_at = removed.removed_at;
    let from = ContinuedFrom::PushedBranch {
        branch,
        commit: tip,
        kept: None,
    };
    Ok(NewerCopy {
        removed,
        kept_package,
        taken_over: TakenOver { packaged_at, from },
    })
}

pub(super) fn keeping(mut taken_over: TakenOver, kept: Option<CheckpointNumber>) -> TakenOver {
    if let ContinuedFrom::PushedBranch { kept: number, .. } = &mut taken_over.from {
        *number = kept;
    }
    taken_over
}

async fn standing(repo: &Path, tip: &CommitId, head: &CommitId) -> Result<Pushed> {
    let holds = async |descendant: &CommitId, ancestor: &CommitId| {
        let (ancestor, descendant) = (ancestor.as_str(), descendant.as_str());
        git::is_ancestor(repo, ancestor, descendant, git::isolated_command).await
    };
    Ok(
        match (
            tip == head,
            holds(tip, head).await?,
            holds(head, tip).await?,
        ) {
            (true, ..) => Pushed::Same,
            (false, true, _) => Pushed::Ahead,
            (false, false, true) => Pushed::Behind,
            (false, false, false) => Pushed::Diverged,
        },
    )
}

fn at_pushed(package: &Checkpoint, tip: &CommitId) -> Checkpoint {
    Checkpoint {
        head: tip.clone(),
        commit: tip.clone(),
        files_omitted: false,
        name: None,
        ..package.clone()
    }
}

#[cfg(test)]
mod tests;
