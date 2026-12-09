//! Where a new space goes, its repository, or none, and the worktree its
//! start asks for, and the step that records it there.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceName;

use super::{NewSpace, worktree::Worktree};
use crate::{
    config::{Effective, modes::ModeName},
    model::{ChatHome, Space},
    protocol::operations::{QueuedLaunch, WorkspaceStart},
    repository::Selector,
    {chats::NewSpaceRecord, scope::Caller},
};

/// A space without a repository runs in `root_dir`, and only a space with
/// one has a worktree.
pub struct Home<'a> {
    pub repository: Option<RepositoryId>,
    pub worktree: Option<Worktree<'a>>,
}

/// `reused` where the start reopened a workspace. Also says whether its
/// agent waits for the preparation that follows, as a new worktree's does.
pub struct Recorded {
    pub space: Space,
    pub reused: bool,
    pub awaits_preparation: bool,
}

impl Home<'_> {
    pub(super) fn opens_worktree(&self) -> bool {
        self.worktree.is_some()
    }
}

impl Spaces {
    /// The existing workspace a start in `home` reopens, if any.
    pub(super) async fn reopened_space(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
    ) -> Result<Option<SpaceId>> {
        let (Some(repository), Some(Worktree::Opening(opening))) =
            (&home.repository, &home.worktree)
        else {
            return Ok(None);
        };
        let reopened = match &opening.start {
            WorkspaceStart::Branch(branch) => {
                let repo = daemon.repositories().repository(repository.into()).await?;
                self.opening_owner(daemon, &repo, branch).await?
            }
            WorkspaceStart::PullHead { url, head } => {
                self.pull_workspace(repository, url, head.number).await?
            }
            WorkspaceStart::Workspace(workspace) => Some(self.workspace(workspace).await?),
            WorkspaceStart::Name(_)
            | WorkspaceStart::Typed(_)
            | WorkspaceStart::Commit
            | WorkspaceStart::Copy { .. } => None,
        };
        Ok(reopened.map(|workspace| workspace.id))
    }

    /// Those of the workspace an opening names, its worktree's file
    /// included, or of the parent a child goes below, else the
    /// repository's. For a space without a repository the global config's.
    /// With the mode files beside them.
    pub(super) async fn home_settings(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
        parent: Option<&SpaceId>,
    ) -> Result<Effective> {
        let repository = home.repository.as_ref();
        match &home.worktree {
            Some(Worktree::Opening(opening)) => {
                if let WorkspaceStart::Workspace(workspace) = &opening.start {
                    let workspace = self.workspace(workspace).await?;
                    return daemon
                        .settings()
                        .workspace_settings_with_templates(&workspace)
                        .await;
                }
            }
            Some(Worktree::Child(_)) => {
                let parent = self.space_by_id(parent.context("a child names its parent")?);
                return (daemon
                    .settings()
                    .space_settings_with_templates(&parent.await?, repository))
                .await;
            }
            None => {}
        }
        match repository {
            Some(repository) => {
                daemon
                    .settings()
                    .repository_settings_with_templates(repository)
                    .await
            }
            None => (self.config.current())
                .resolve_with_template_files(&Default::default(), &self.paths),
        }
    }

    /// A space with a worktree takes its branch's; one without is named
    /// after where it runs.
    pub(super) async fn home_name(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
        mode: &ModeName,
    ) -> Result<Option<SpaceName>> {
        if home.opens_worktree() {
            return Ok(None);
        }
        let name = match &home.repository {
            Some(repository) => {
                let repository = daemon.repositories().repository(repository.into()).await?;
                ChatHome::Checkout(&repository).chat_name(mode)
            }
            None => {
                let root_dir = self.config.current().root_dir(&self.paths)?;
                ChatHome::Root(&root_dir).chat_name(mode)
            }
        };
        Ok(Some(SpaceName::derive(&name, "chat")))
    }

    /// Runs the worktree step where the start asks for a worktree, which
    /// records the new space with it. A space without one is recorded with
    /// `agent`, and refused without one. A scoped `caller` takes over no
    /// workspace outside its scope.
    pub(super) async fn record_space(
        &self,
        daemon: &dyn Daemon,
        Home {
            repository,
            worktree,
        }: Home<'_>,
        new: NewSpace,
        agent: Option<&QueuedLaunch>,
        caller: &Caller,
    ) -> Result<Recorded> {
        match worktree {
            Some(worktree) => {
                let repository = repository.context("a worktree is of a repository")?;
                let added = self.add_worktree(daemon, repository, worktree, new, caller);
                Ok(added.await?.into())
            }
            None => {
                let space = self.record_new_space(daemon, repository, new, agent);
                Ok(Recorded {
                    space: space.await?,
                    reused: false,
                    awaits_preparation: false,
                })
            }
        }
    }

    /// The parent must take a space of its repository.
    async fn record_new_space(
        &self,
        daemon: &dyn Daemon,
        repository: Option<RepositoryId>,
        NewSpace {
            name,
            parent,
            disposable,
            pooled,
            ..
        }: NewSpace,
        agent: Option<&QueuedLaunch>,
    ) -> Result<Space> {
        let agent = agent.context("a space without a worktree starts with an agent")?;
        let repository = repository.map(Selector::from);
        (self.ensure_parent_takes(daemon, repository.as_ref(), parent.as_ref())).await?;
        let new = NewSpaceRecord {
            name: name.context("a space without a worktree is named")?,
            agent: agent.agent.clone(),
            mode: (agent.mode.clone()).unwrap_or(ModeName::DEFAULT),
            narrowing: agent.narrowing,
            origin: None,
            parent,
            priority: None,
            disposable,
            pooled,
        };
        self.record_space_without_worktree(daemon, repository, new)
            .await
    }
}
