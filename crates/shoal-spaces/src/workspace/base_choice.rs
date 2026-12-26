use anyhow::{Context as _, Result, bail, ensure};
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;
use shoal_store::State;
use std::path::Path;

use super::stack::{self, BaseChoice};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::git::{self, default_branch::DefaultBranchLookup};
use crate::model::{EventCause, Workspace};
use crate::refusal::{Reason, Refusal};

/// A base as `shoal branch base set` or `clear` names it, resolved against
/// Git before the store decides what it means.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Named {
    Workspace(SpaceId),
    /// `branch` is the name a workspace's branch would have, for a local or
    /// remote branch.
    Branch {
        reference: String,
        branch: Option<BranchName>,
    },
    /// Clearing compares with the default branch, without a base workspace.
    Default(String),
}

/// `owner` is the workspace whose items a change claims with its own.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Planned {
    choice: BaseChoice,
    owner: Option<SpaceId>,
}

impl Spaces {
    pub async fn check_base_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        base: Option<&str>,
    ) -> Result<()> {
        let (workspace, named) = self.chosen_base(daemon, selector, base).await?;
        plan(&self.store.state(), &workspace.id, &named).map(drop)
    }

    pub async fn set_base_workspace(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        base: Option<String>,
    ) -> Result<Workspace> {
        let (workspace, named) = self.chosen_base(daemon, selector, base.as_deref()).await?;
        let planned = plan(&self.store.state(), &workspace.id, &named)?;
        // The PR sweep restacks under a claim on the items of a base and the
        // workspaces stacked on it, so a change cannot land between its
        // retarget and its recorded move, nor stack a workspace on a base it
        // is removing.
        let claimed = planned.owner.iter().chain([&workspace.id]);
        let wanted = Wanted::exclusive(ClaimKind::SpaceItems, claimed);
        let id = workspace.id.clone();
        (self.claims)
            .write_unclaimed(wanted, move |tx| {
                ensure!(
                    plan(&tx.state(), &id, &named)? == planned,
                    "the workspace's base changed meanwhile; try again"
                );
                stack::choose_base(tx, &id, &planned.choice, EventCause::Manual)
            })
            .await?;
        self.workspace_by_id(&workspace.id).await
    }

    async fn chosen_base(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        base: Option<&str>,
    ) -> Result<(Workspace, Named)> {
        let workspace = self.workspace(selector).await?;
        workspace.require_branch("choosing a base branch")?;
        let repo = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        let named = match base {
            None => {
                let lookup = DefaultBranchLookup::Cached;
                let default = git::default_branch::resolve(&repo.path, lookup).await?;
                Named::Default(git::local_ref(&default))
            }
            Some(base) => {
                let state = self.store.state();
                match named_workspace(&state, workspace.repository_id(), base)? {
                    Some(id) => Named::Workspace(id),
                    None => named_branch(&repo.path, base).await?,
                }
            }
        };
        Ok((workspace, named))
    }
}

/// A workspace's selector, or the name of its branch while Git may not have
/// that branch yet.
fn named_workspace(
    state: &State,
    repository_id: &RepositoryId,
    base: &str,
) -> Result<Option<SpaceId>> {
    let selected = match SpaceSelector::parse(base) {
        Ok(selector) => crate::spaces::selected(state, &selector)?,
        Err(_) => None,
    };
    if let Some(id) = selected.filter(|id| shoal_store::spaces::is_workspace(state, id)) {
        return Ok(Some(id));
    }
    Ok(stack::owner(state, repository_id, &base.into()))
}

/// As `--base` resolves it, without fetching: the default, a local branch or
/// a remote one, never a tag or a commit.
async fn named_branch(repo: &Path, base: &str) -> Result<Named> {
    let resolved = git::resolve_named_commit(repo, base, git::run_isolated).await;
    let Ok((_, reference)) = resolved else {
        let missing = format!("no workspace or branch {base} to build on");
        return Err(Refusal::new(Reason::NotFound, missing).into());
    };
    let branch = if let Some(local) = git::strip_local(&reference) {
        Some(BranchName::from(local))
    } else if git::strip_remote(&reference).is_some() {
        git::remote_branch(repo, &reference)
            .await?
            .map(|(_, branch)| branch)
    } else {
        bail!("{base} is not a branch; name a workspace or a local or remote branch");
    };
    Ok(Named::Branch { reference, branch })
}

/// What the workspace would build on. It refuses a base that would make a
/// cycle or change nothing, so the check before a confirmation and the
/// change agree.
fn plan(state: &State, id: &SpaceId, named: &Named) -> Result<Planned> {
    let repository_id = shoal_store::spaces::repository_of(state, id)
        .with_context(|| format!("workspace {id} has no repository"))?;
    let stacked = |owner: &SpaceId| -> Result<BaseChoice> {
        let shown = shoal_store::spaces::shown(state, owner).to_string();
        stack::ensure_base(state, &repository_id, owner, &shown)?;
        stack::ensure_acyclic(state, id, owner)?;
        BaseChoice::workspace(state, owner)
    };
    let unstacked = |reference: &str| BaseChoice {
        worktree: None,
        reference: reference.to_owned(),
        merged_head: None,
    };
    let (choice, owner) = match named {
        Named::Workspace(base) => (stacked(base)?, Some(base.clone())),
        Named::Branch { reference, branch } => {
            match (branch.as_ref()).and_then(|branch| stack::owner(state, &repository_id, branch)) {
                // A remote branch as the user named it stays the comparison.
                Some(owner) => {
                    let reference = reference.clone();
                    (
                        BaseChoice {
                            reference,
                            ..stacked(&owner)?
                        },
                        Some(owner),
                    )
                }
                None => (unstacked(reference), None),
            }
        }
        Named::Default(reference) => (unstacked(reference), None),
    };
    let row = shoal_store::spaces::workspace_row(state, id)
        .with_context(|| format!("workspace {id} has no worktree"))?;
    ensure!(
        row.base().is_some(),
        "the workspace's preparation has not recorded where it starts yet"
    );
    ensure!(
        choice.changes(row),
        "the workspace already builds on that base"
    );
    Ok(Planned { choice, owner })
}

#[cfg(test)]
mod tests;
