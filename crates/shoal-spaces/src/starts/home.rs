use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_protocol::space_names::SpaceName;

use super::{NewSpace, worktree::Worktree};
use crate::{
    config::{Effective, modes::ModeName},
    model::Space,
    protocol::operations::{QueuedLaunch, WorkspaceStart},
    repository::Selector,
    {
        chats::{NewSpaceRecord, StartedWith},
        scope::Caller,
        start_plan::Planned,
    },
};

pub struct Home<'a> {
    pub repository: Option<RepositoryId>,
    pub worktree: Planned<Worktree<'a>>,
}

pub struct Recorded {
    pub space: Space,
    /// The start made this space, whatever worktree it works in.
    pub new_space: bool,
    /// The space or its worktree was there before, so the worktree's
    /// post-setup hook does not run.
    pub reused: bool,
    pub awaits_preparation: bool,
}

impl Home<'_> {
    pub(super) fn opens_worktree(&self) -> bool {
        self.worktree.opened().is_some()
    }
}

impl Spaces {
    pub(super) async fn reopened_space(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
    ) -> Result<Option<SpaceId>> {
        let (Some(repository), Some(Worktree::Opening(opening))) =
            (&home.repository, home.worktree.opened())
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

    pub(super) async fn home_settings(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
        parent: &SpaceId,
    ) -> Result<Effective> {
        let repository = home.repository.as_ref();
        match home.worktree.opened() {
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
                let parent = self.space_by_id(parent);
                return (daemon
                    .settings()
                    .space_settings_with_templates(&parent.await?, repository))
                .await;
            }
            Some(Worktree::Existing(worktree)) => {
                if let Some(settings) = self.existing_settings(daemon, worktree).await? {
                    return Ok(settings);
                }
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
                format!("{} {mode}", repository.display_name())
            }
            None => {
                // Without a valid `root_dir`, there is nowhere to start.
                self.config.current().root_dir(&self.paths)?;
                mode.to_string()
            }
        };
        Ok(Some(SpaceName::derive(&name, "chat")))
    }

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
            Planned::Opens(Worktree::Existing(worktree)) => {
                (self.record_in_existing(daemon, &worktree, new, agent, caller)).await
            }
            Planned::Opens(Worktree::Opening(opening)) => {
                let repository = repository.context("a worktree is of a repository")?;
                let opened = self.open_worktree(daemon, repository, *opening, new, caller);
                Ok(opened.await?.into())
            }
            Planned::Opens(Worktree::Child(child)) => {
                let repository = repository.context("a worktree is of a repository")?;
                let added = self.add_child(daemon, &repository, child, new);
                Ok(added.await?.into())
            }
            Planned::Left { base } => {
                let worktree = Planned::Left { base };
                let space = self.record_new_space(daemon, (repository, worktree), new, agent);
                Ok(Recorded {
                    space: space.await?,
                    new_space: true,
                    reused: false,
                    awaits_preparation: false,
                })
            }
        }
    }

    pub(super) async fn record_new_space(
        &self,
        daemon: &dyn Daemon,
        (repository, worktree): (Option<RepositoryId>, Planned<WorktreeId>),
        NewSpace {
            labels,
            name,
            parent,
            disposable,
            pooled,
            ..
        }: NewSpace,
        agent: Option<&QueuedLaunch>,
    ) -> Result<Space> {
        let agent = agent.context("a space without a worktree of its own starts with an agent")?;
        let repository = repository.map(Selector::from);
        (self.ensure_parent_takes(daemon, repository.as_ref(), &parent)).await?;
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
        let with = StartedWith { labels, worktree };
        (self.record_started_chat(daemon, repository, new, with)).await
    }
}
