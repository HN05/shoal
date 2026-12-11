//! Giving a workspace the space it is opened below: the space of the
//! caller that opened it, or another space it names.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::tree::Parent;
use anyhow::{Result, bail, ensure};
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::NewWorkspace;
use crate::{
    model::{OpenedWorkspace, Repository, Space, Workspace},
    protocol::CopySource,
    {removing::Removing, scope::Caller, spaces},
};
use shoal_core::launches::SpaceRepository;
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    /// Leaves out what `options` say.
    pub async fn create_child(
        &self,
        daemon: &dyn Daemon,
        parent: &SpaceSelector,
        name: String,
        base: Option<String>,
        options: crate::protocol::CreationOptions,
    ) -> Result<Workspace> {
        let (parent, repo) = self.child_parent(daemon, parent, None).await?;
        let (repo, git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(&repo.id))
            .await?;
        shoal_refs::check_branch_name(&name)?;
        let branch = self.available_branch(&repo, &name).await?;
        self.create_branch_workspace(
            daemon,
            &repo,
            name,
            branch,
            super::creation::WorkspaceSource::New {
                base,
                parent: Some(parent.id),
            },
            NewWorkspace {
                options,
                ..Default::default()
            },
            git,
        )
        .await
    }

    /// Returns the repository the child goes in: the parent's own, or for a
    /// chat without one that of the workspace `copy` copies. A child on a
    /// branch of such a chat names none.
    pub async fn child_parent(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        copy: Option<&CopySource>,
    ) -> Result<(Space, Repository)> {
        let parent = self.space(selector).await?;
        let repository = match (parent.repository_id(), copy) {
            (Some(own), _) => own.clone(),
            (None, Some(copy)) => self.copied_repository(copy).await?,
            (None, None) => bail!(
                "{} belongs to no repository to create a child workspace in; create it below \
                 a space of the child's repository, or copy a workspace with --copy",
                parent.label()
            ),
        };
        let repository = daemon
            .repositories()
            .repository(crate::repository::Selector::from(repository))
            .await?;
        Ok((parent, repository))
    }

    /// Makes it top-level, below space 0, when `parent` is none or gone. A
    /// workspace split from another stays below it.
    pub async fn assign_parent(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceId,
        parent: Option<SpaceId>,
    ) -> Result<()> {
        let workspace = workspace.to_owned();
        let held = [self.space_removals.clone(), self.completed_owners.clone()];
        let parent = self.parent_link(daemon, parent).await?;
        self.store
            .write(move |tx| assign(tx, &workspace, parent.as_ref(), &held))
            .await
    }

    /// [`Self::open_branch_with`] below `parent`. A scoped `caller` takes over no
    /// existing workspace outside its scope.
    #[expect(
        clippy::too_many_arguments,
        reason = "what the branch opens with and below, beside the daemon"
    )]
    pub async fn open_branch_below(
        &self,
        daemon: &dyn Daemon,
        repository: crate::repository::Selector,
        branch: &str,
        base: Option<String>,
        new: NewWorkspace<'_>,
        parent: Option<SpaceId>,
        caller: &Caller,
    ) -> Result<OpenedWorkspace> {
        self.ensure_parent_repository(daemon, &repository, parent.as_ref())
            .await?;
        let new = NewWorkspace {
            parent: parent.clone(),
            ..new
        };
        let mut opened = self
            .open_branch_with(daemon, repository, branch, base, new)
            .await?;
        if opened.reused {
            (self.ensure_takes_over(daemon, &opened.workspace, caller)).await?;
        }
        opened.workspace = self
            .give_to_parent(daemon, &SpaceSelector::id(&opened.workspace.id), parent)
            .await?;
        Ok(opened)
    }

    pub async fn ensure_takes_over(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        caller: &Caller,
    ) -> Result<()> {
        let space = crate::model::Space::from(workspace.clone());
        daemon
            .coordination()
            .ensure_reaches(
                daemon.coordination_daemon(),
                caller,
                &space,
                Question::Control,
            )
            .await
    }

    pub async fn create_workspace_below(
        &self,
        daemon: &dyn Daemon,
        repository: crate::repository::Selector,
        name: String,
        base: Option<String>,
        new: NewWorkspace<'_>,
        parent: Option<SpaceId>,
    ) -> Result<Workspace> {
        self.ensure_parent_repository(daemon, &repository, parent.as_ref())
            .await?;
        let new = NewWorkspace {
            parent: parent.clone(),
            ..new
        };
        let workspace = self
            .create_workspace_with(daemon, repository, name, base, new)
            .await?;
        self.give_to_parent(daemon, &SpaceSelector::id(&workspace.id), parent)
            .await
    }

    /// Refuses before creating anything.
    pub async fn ensure_parent_repository(
        &self,
        daemon: &dyn Daemon,
        repository: &crate::repository::Selector,
        parent: Option<&SpaceId>,
    ) -> Result<()> {
        self.ensure_parent_takes(daemon, Some(repository), parent)
            .await
    }

    /// Judges a parent another joined machine runs as the hub lists it. A
    /// chat without a repository has none.
    pub async fn ensure_parent_takes(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&crate::repository::Selector>,
        parent: Option<&SpaceId>,
    ) -> Result<()> {
        let Some(parent) = parent.cloned() else {
            return Ok(());
        };
        let repository = match repository {
            Some(repository) => Some(
                daemon
                    .repositories()
                    .repository(repository.clone())
                    .await?
                    .id,
            ),
            None => None,
        };
        if self.find_space(&parent).await?.is_none()
            && daemon.hub().space_elsewhere(&parent).await.is_some()
        {
            let repository = repository.as_ref();
            return daemon
                .hub()
                .ensure_parent_elsewhere(None, repository, &parent)
                .await;
        }
        self.store
            .read(move |db| {
                crate::tree::ready_parent(db, repository.as_ref(), &parent)?;
                Ok(())
            })
            .await
    }

    /// The parent a new space's record names: one here, else one another
    /// joined machine runs, as the hub lists it. Below space 0 a space is
    /// top-level, and its record names none.
    pub async fn parent_space_id(
        &self,
        daemon: &dyn Daemon,
        selector: Option<&SpaceSelector>,
    ) -> Result<Option<SpaceId>> {
        match selector {
            Some(selector) => Ok(self.parent_id(daemon, selector).await?.unless_root()),
            None => Ok(None),
        }
    }

    /// The ID of the space `selector` names as a parent, which may be
    /// space 0.
    pub(crate) async fn parent_id(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<SpaceId> {
        match selector.selects_root() {
            true => Ok(SpaceId::root()),
            false => self.space_id_anywhere(daemon, selector).await,
        }
    }

    /// A child shares its parent's repository. For a parent another joined
    /// machine runs, this machine's registration of the repository the hub
    /// lists it in.
    pub async fn parent_repository(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<SpaceRepository> {
        let id = self.parent_id(daemon, selector).await?;
        let held = id.clone();
        let facts = (self.store)
            .read(move |db| shoal_store::spaces::facts(db, &held))
            .await?;
        match facts {
            Some(facts) => Ok(match facts.repository {
                Some(repository) => SpaceRepository::Registered(repository),
                None => SpaceRepository::Without,
            }),
            None => daemon.hub().repository_elsewhere(&id).await,
        }
    }

    pub async fn give_to_parent(
        &self,
        daemon: &dyn Daemon,
        workspace: &SpaceSelector,
        parent: Option<SpaceId>,
    ) -> Result<Workspace> {
        let id = self.workspace(workspace).await?.id;
        self.assign_parent(daemon, &id, parent).await?;
        self.workspace_by_id(&id).await
    }
}

/// An unknown parent, or a chat being removed, leaves the workspace
/// top-level. A workspace below a chat being removed stays there: the removal
/// listed it after reserving the chat, on this one thread, and takes it. A
/// parent the workspace already has stays, as one another joined machine
/// runs, which its creation recorded once the hub listed it. A new `parent`
/// the hub lists elsewhere takes it, and its own machine decides what it
/// takes.
fn assign(
    tx: &Write<'_>,
    workspace: &SpaceId,
    parent: Option<&Parent>,
    [removing, owners]: &[Removing; 2],
) -> Result<()> {
    // A removal decided by the space the workspace is below keeps it there.
    ensure!(
        !crate::store::lifecycle::in_state(tx, workspace, crate::state::WorkspaceState::Removing)?,
        "the workspace is being removed"
    );
    let current = crate::tree::parent_id(&tx.state(), workspace);
    let wanted = parent.map(|parent| &parent.id);
    if wanted.is_some() && wanted == current.as_ref() {
        return Ok(());
    }
    if let Some(current) = &current
        && shoal_store::spaces::is_workspace(&tx.read(), current)?
    {
        return Ok(());
    }
    if let Some(current) = current.as_ref().filter(|current| Some(*current) != wanted) {
        ensure!(
            !removing.reserved(current) && !owners.reserved(current),
            "a removal of the chat that opened the workspace, or of its workspaces, holds it"
        );
    }
    // A chat being removed takes no new workspace, nor does a space that is
    // gone. One already below it stays there.
    let parent = match parent
        .filter(|parent| !removing.reserved(&parent.id) || current.as_ref() == Some(&parent.id))
    {
        Some(parent)
            if parent.elsewhere.is_some() || spaces::space_name(tx, &parent.id)?.is_some() =>
        {
            Some(parent)
        }
        _ => None,
    };
    if parent.map(|parent| &parent.id) != current.as_ref() {
        match parent {
            Some(parent) => {
                let repository: RepositoryId = tx.query_row(
                    "SELECT repository_id FROM spaces WHERE id=?1",
                    [workspace],
                    |row| row.get(0),
                )?;
                crate::tree::place_below(tx, Some(&repository), workspace, parent)?;
            }
            None => crate::tree::set_parent(tx, workspace, None)?,
        }
    }
    Ok(())
}
