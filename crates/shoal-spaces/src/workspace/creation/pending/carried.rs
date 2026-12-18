//! What a package of a workspace still preparing carries of its preparation,
//! which the machine the package goes to carries out as a new start's.
//! `docs/design/hub.md#hand-over` says when a package carries it.
use anyhow::Result;
use shoal_protocol::model::{Head, KeptPreparation, PreparedBranch, Space};
use shoal_store::State;

use super::super::{BaseRef, base_ref};
use super::{PendingBase, PendingSource, PendingWorktree, rows};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::state::WorkspaceState;

impl PendingWorktree {
    /// Where its branch comes from, with its base, for another machine to
    /// create it from: none for a worktree made from what only this machine
    /// has, such as another space's branch, a copy, files, a checkpoint or
    /// a local branch, or with a Git profile, or one that converts a chat.
    fn carried(&self) -> Option<(PreparedBranch, Option<String>)> {
        if self.git_profile.is_some() || self.mode.is_some() {
            return None;
        }
        let base = |base: &Option<PendingBase>| match base {
            None => Some(None),
            Some(PendingBase::Ref(base)) => Some(Some(base.clone())),
            Some(PendingBase::Space(_)) => None,
        };
        match &self.source {
            PendingSource::New {
                base: at,
                files: None,
            } => Some((PreparedBranch::New, base(at)?)),
            PendingSource::Existing { branch, base: at } if branch.remote.is_some() => {
                Some((PreparedBranch::Remote, base(at)?))
            }
            PendingSource::New { .. }
            | PendingSource::Existing { .. }
            | PendingSource::Commit { .. }
            | PendingSource::Copy { .. }
            | PendingSource::Restore { .. }
            | PendingSource::Outside { .. } => None,
        }
    }
}

impl Spaces {
    /// What a package of `space` carries in place of its worktree: the
    /// inputs of its preparation, while it prepares from what another
    /// machine has too. A base names that only while the remote has it: the
    /// default branch or a remote's branch, not a local branch that may hold
    /// unpushed commits. None for any other space.
    pub(crate) async fn kept_preparation(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Result<Option<KeptPreparation>> {
        let Some(kept) = planned_preparation(&self.store.state(), space)? else {
            return Ok(None);
        };
        let (Some(base), Some(repository)) = (&kept.base, space.repository_id()) else {
            return Ok(Some(kept));
        };
        let repository = daemon.repositories().repository(repository.into()).await?;
        Ok(match base_ref(&repository.path, base).await? {
            BaseRef::Default(_) | BaseRef::Remote(..) => Some(kept),
            BaseRef::Local => None,
        })
    }
}

/// What a package of `space` carries in place of its worktree by its
/// preparation's plan, whatever its base names.
fn planned_preparation(state: &State, space: &Space) -> Result<Option<KeptPreparation>> {
    let Some(worktree) = space.worktree() else {
        return Ok(None);
    };
    let Head::Branch(branch) = &worktree.head else {
        return Ok(None);
    };
    if worktree.state != WorkspaceState::Preparing {
        return Ok(None);
    }
    let Some(plan) = rows::read_worktree(state, &worktree.id)? else {
        return Ok(None);
    };
    Ok(plan.carried().map(|(from, base)| KeptPreparation {
        worktree_id: worktree.id.clone(),
        branch: branch.clone(),
        from,
        base,
        setup_skipped: worktree.setup_skipped,
    }))
}

#[cfg(test)]
mod tests;
