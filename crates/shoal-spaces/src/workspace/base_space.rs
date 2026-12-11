use anyhow::{Result, bail};
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_refs::BranchName;
use shoal_store::Read;

use super::creation::{WorkspaceSource, start_on_space_branch};
use super::stack;
use crate::Spaces;
use crate::daemon::Daemon;
use crate::model::{EventCause, Repository, Space, Workspace};
use crate::refusal::{Reason, Refusal};

/// What a `--base` names: a space, by its number or ID, or else a Git ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NamedBase {
    Ref(String),
    Space(SpaceId),
}

/// Where the branch of a base space stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaseBranch {
    /// A workspace whose worktree holds this branch.
    Ready(BranchName),
    /// A chat, a workspace at a commit, or one whose worktree is still to
    /// be created, any of which may get a branch later.
    Waiting(SpaceName),
    Gone,
}

/// `space` is none once the base space is removed.
pub fn base_branch(space: Option<Space>) -> BaseBranch {
    let Some(space) = space else {
        return BaseBranch::Gone;
    };
    match space.into_workspace() {
        Ok(workspace) if !workspace.checkout.is_pending() => match workspace.branch() {
            Some(branch) => BaseBranch::Ready(branch.clone()),
            None => BaseBranch::Waiting(workspace.name),
        },
        Ok(workspace) => BaseBranch::Waiting(workspace.name),
        Err(chat) => BaseBranch::Waiting(chat.name),
    }
}

/// Whether `base` names a space, by its number or ID, rather than a ref.
pub fn names_space(base: &str) -> bool {
    SpaceSelector::parse(base).is_ok()
}

impl Spaces {
    /// A `--base` that names a space waits in a pending plan for the
    /// space's branch. Any other base resolves now: a space's branch must
    /// then exist already.
    pub(super) async fn settle_base_space(
        &self,
        repository: &RepositoryId,
        source: WorkspaceSource,
        pending: bool,
    ) -> Result<(WorkspaceSource, Option<SpaceId>)> {
        let named = match &source {
            WorkspaceSource::New {
                base: Some(base), ..
            }
            | WorkspaceSource::Existing {
                base: Some(base), ..
            } => self.named_base(repository, base).await?,
            _ => return Ok((source, None)),
        };
        let NamedBase::Space(space) = named else {
            return Ok((source, None));
        };
        Ok(match source {
            WorkspaceSource::New { parent, .. } if pending => {
                (WorkspaceSource::New { base: None, parent }, Some(space))
            }
            WorkspaceSource::New { parent, .. } => {
                let base = Some(self.branch_now(&space).await?.to_string());
                (WorkspaceSource::New { base, parent }, None)
            }
            WorkspaceSource::Existing {
                branch,
                restores: None,
                ..
            } if pending => {
                let source = WorkspaceSource::Existing {
                    branch,
                    base: None,
                    restores: None,
                };
                (source, Some(space))
            }
            WorkspaceSource::Existing {
                branch, restores, ..
            } => {
                let base = Some(self.branch_now(&space).await?.to_string());
                let source = WorkspaceSource::Existing {
                    branch,
                    base,
                    restores,
                };
                (source, None)
            }
        })
    }

    /// The ref a workspace at a commit starts from: the branch of the space
    /// `base` names, which must have one now, or else `base` itself.
    pub(super) async fn commit_base(
        &self,
        repository: &RepositoryId,
        base: Option<String>,
    ) -> Result<Option<String>> {
        let Some(base) = base else {
            return Ok(None);
        };
        Ok(Some(match self.named_base(repository, &base).await? {
            NamedBase::Ref(base) => base,
            NamedBase::Space(space) => self.branch_now(&space).await?.to_string(),
        }))
    }

    /// Refuses a space of another repository, and a number or ID that
    /// selects no space.
    pub(crate) async fn named_base(
        &self,
        repository: &RepositoryId,
        base: &str,
    ) -> Result<NamedBase> {
        let Ok(selector) = SpaceSelector::parse(base) else {
            return Ok(NamedBase::Ref(base.to_owned()));
        };
        let (repository, shown) = (repository.clone(), base.to_owned());
        self.store
            .read(move |db| base_space(db, &repository, &selector, &shown))
            .await
            .map(NamedBase::Space)
    }

    pub async fn base_branch_of(&self, space: &SpaceId) -> Result<BaseBranch> {
        Ok(base_branch(self.find_space(space).await?))
    }

    /// The branch of `space`, which a creation that cannot wait needs now.
    async fn branch_now(&self, space: &SpaceId) -> Result<BranchName> {
        match self.base_branch_of(space).await? {
            BaseBranch::Ready(branch) => Ok(branch),
            BaseBranch::Waiting(name) => bail!(
                "base space {name} has no branch yet; a start, whose worktree waits for it, takes it as --base"
            ),
            BaseBranch::Gone => bail!("base space {space} is gone"),
        }
    }

    /// The base space of the pending workspace `id` whose branch it still
    /// waits for, by name.
    pub async fn unready_base_space(&self, id: &SpaceId) -> Result<Option<SpaceName>> {
        let Some(space) = self.pending_base_space(id).await? else {
            return Ok(None);
        };
        Ok(match self.base_branch_of(&space).await? {
            BaseBranch::Waiting(name) => Some(name),
            BaseBranch::Ready(_) | BaseBranch::Gone => None,
        })
    }

    /// Reads the base the pending `workspace` left to its creation, and
    /// stacks it on the workspace whose branch that is.
    pub(super) async fn settle_pending_base(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<()> {
        self.start_on_base_space(workspace).await?;
        let selector = crate::repository::Selector::from(workspace.repository_id());
        let repo = daemon.repositories().repository(selector).await?;
        self.stack_on_base_owner(&repo, &workspace.id).await
    }

    /// The pending workspace `id` stacks on the workspace whose branch its
    /// `--base` ref names. Its record found none where the branch did not
    /// exist yet, as a blocked start's ref may name a branch its blockers
    /// make.
    async fn stack_on_base_owner(&self, repo: &Repository, id: &SpaceId) -> Result<()> {
        let Some(base) = self.pending_base_ref(id).await? else {
            return Ok(());
        };
        let Some(branch) = stack::base_branch(&repo.path, &base).await? else {
            return Ok(());
        };
        self.stack_on_branch_owner(&repo.id, id, &branch).await
    }

    /// Stacks the workspace `id` on the workspace that owns `branch` in the
    /// repository `repository_id`, once no base change claims their items.
    pub(super) async fn stack_on_branch_owner(
        &self,
        repository_id: &RepositoryId,
        id: &SpaceId,
        branch: &BranchName,
    ) -> Result<()> {
        let owner = self.branch_owner_in(repository_id, branch).await?;
        let Some(owner) = owner.filter(|owner| owner != id) else {
            return Ok(());
        };
        let wanted = Wanted::exclusive(ClaimKind::SpaceItems, [&owner, id]);
        let id = id.clone();
        (self.claims)
            .write_unclaimed(wanted, move |tx| {
                stack::stack_unless_stacked(tx, &id, &owner, EventCause::Manual)
            })
            .await
    }

    /// Starts the pending `workspace` from its base space's branch and
    /// stacks it on that space, in one transaction once no base change
    /// claims their items. Refuses a base space that is gone or has no
    /// branch, which fails the creation.
    async fn start_on_base_space(&self, workspace: &Workspace) -> Result<()> {
        let Some(space) = self.pending_base_space(&workspace.id).await? else {
            return Ok(());
        };
        let branch = match self.base_branch_of(&space).await? {
            BaseBranch::Ready(branch) => branch,
            BaseBranch::Waiting(name) => bail!("its base space {name} has no branch yet"),
            BaseBranch::Gone => {
                bail!("its base space {space} was removed before its worktree was created")
            }
        };
        let wanted = Wanted::exclusive(ClaimKind::SpaceItems, [&space, &workspace.id]);
        let id = workspace.id.clone();
        (self.claims)
            .write_unclaimed(wanted, move |tx| {
                start_on_space_branch(tx, &id, &space, &branch)
            })
            .await
    }
}

/// The space `selector` selects in `repository`, which `shown` names.
fn base_space(
    db: &Read<'_>,
    repository: &RepositoryId,
    selector: &SpaceSelector,
    shown: &str,
) -> Result<SpaceId> {
    let unknown = || Refusal::new(Reason::NotFound, format!("no space {shown} to build on"));
    let id = crate::spaces::selected(db, selector)?.ok_or_else(unknown)?;
    let facts = shoal_store::spaces::facts(db.state(), &id).ok_or_else(unknown)?;
    if facts.repository.as_ref() != Some(repository) {
        bail!("base space {shown} belongs to another repository");
    }
    Ok(id)
}

#[cfg(test)]
mod tests;
