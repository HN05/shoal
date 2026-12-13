//! Reverting a merged PR's merge in a workspace's worktree, as `shoal pr
//! revert` does where the forge cannot.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::forge::items::revert::MergeFacts;
use crate::{git, model::Workspace, state::WorkspaceState};
use anyhow::{Context, Result, bail};
use shoal_core::config::git_profiles::Git as Profiles;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::CommitId;

use git::revert::{Merge, Merged, Publishing, Reverted, Reverting};

impl Spaces {
    /// Commit the revert of `merged`'s merge with `message` on `start`,
    /// the worktree's HEAD before the revert began, unless an earlier
    /// call committed it there. The lifecycle reservation and the
    /// repository's Git gate exclude removal, renames and restores
    /// meanwhile. A worktree that is no longer the recorded one, or is off
    /// its branch, is refused before Git changes anything, and a revert
    /// that conflicts is abandoned. Whatever fails, the revert is made once
    /// its commit is there, as the revert's decisions take a failure here
    /// for one before the commit.
    pub async fn revert_merge(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        (merged, message, start): (&MergeFacts, &str, &CommitId),
    ) -> Result<()> {
        let workspace = self.workspace(selector).await?;
        let reverting = (merged, message, start);
        let made = self.commit_revert(daemon, &workspace.id, reverting).await;
        match made {
            Err(error)
                if git::revert::committed(&workspace.path, message, start)
                    .await
                    .is_ok_and(|made| made) =>
            {
                crate::log!(
                    "{} holds its revert commit despite: {error:#}",
                    workspace.name
                );
                Ok(())
            }
            made => made,
        }
    }

    /// Commit the revert under the lifecycle reservation of the workspace
    /// `id`.
    async fn commit_revert(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (merged, message, start): (&MergeFacts, &str, &CommitId),
    ) -> Result<()> {
        let reserved = self.reserve_lifecycle(id, WorkspaceState::Updating).await?;
        let workspace = self.workspace_by_id(id).await?;
        let state = reserved.previous();
        let result = (self.revert(daemon, &workspace, state, (merged, message, start))).await;
        (self.release_lifecycle(reserved, workspace.error.clone())).await?;
        result
    }

    async fn revert(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        state: WorkspaceState,
        (merged, message, start): (&MergeFacts, &str, &CommitId),
    ) -> Result<()> {
        crate::target_checks::ready(workspace, state).require()?;
        let branch = workspace.require_branch("reverting a merge")?;
        let _git = self.gates.lock_git(workspace.repository_id()).await;
        self.verify_checkout(daemon, workspace, Some(branch.as_str()))
            .await?;
        let facts = Merged {
            merge_commit: &merged.merge_commit,
            head: &merged.head,
            commits: &merged.commits,
            head_ref: merged.head_ref.as_deref(),
        };
        let merge = Merge::of(&workspace.path, &facts).await?;
        let publishing = self.publishing(daemon, workspace).await?;
        let reverting = Reverting {
            merge: &merge,
            message,
            start,
        };
        outcome(git::revert::revert(&workspace.path, &reverting, &publishing).await?)
    }

    /// The workspace's configured `[env]` and the settings of its
    /// `agents.git_profile`, which every publish's Git commands take, so the
    /// revert commits as a published change would.
    async fn publishing(&self, daemon: &dyn Daemon, workspace: &Workspace) -> Result<Publishing> {
        let config = self.config.current();
        let settings = daemon
            .settings()
            .workspace_settings_from(&config, workspace)
            .await?;
        let repository = Some(workspace.repository_id());
        let environment = (self.hook_environment(daemon, workspace, repository, &settings)).await?;
        let profile = profile_settings(
            &config.machine.git_profiles,
            settings.agents.git_profile.as_deref(),
        )?;
        Ok(Publishing {
            environment,
            profile,
        })
    }
}

/// The settings of the Git profile `name` names among `profiles`; none
/// without one.
fn profile_settings(profiles: &Profiles, name: Option<&str>) -> Result<Vec<(String, String)>> {
    match name {
        Some(name) => (profiles.profile(name))
            .and_then(|profile| profile.settings())
            .with_context(|| format!("agents.git_profile {name}")),
        None => Ok(Vec::new()),
    }
}

/// A revert that conflicts needs a person or an agent to resolve.
fn outcome(reverted: Reverted) -> Result<()> {
    match reverted {
        Reverted::Committed => Ok(()),
        Reverted::Conflicts(paths) => bail!(
            "the base branch has changed these files since the merge: {}",
            paths.join(", ")
        ),
    }
}

#[cfg(test)]
mod tests;
