use crate::follow_ups::{Call, FollowUps};
use anyhow::{Context as _, Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_store::{State, Write};
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf};

use super::{ExecutionKind, ExecutionKindExt, ProcessDirectories};
use crate::Agents;
use crate::config::Effective;
use crate::daemon::{Daemon, Records};
use crate::fsutil::off_runtime;
use crate::model::ExecutionSpace;
use crate::model::PortReservation;
use crate::model::Repository;
use crate::model::Space;
use crate::model::Workspace;
use shoal_store;

pub enum Home {
    Workspace {
        workspace: Workspace,
        repository: Repository,
        settings: Effective,
    },
    Chat {
        chat: Space,
        repository: Option<Repository>,
        settings: Effective,
        path: PathBuf,
        tmp_dir: Option<PathBuf>,
        records: std::sync::Arc<dyn crate::daemon::Records>,
        /// Its registration must not race them.
        removals: std::sync::Arc<dyn crate::daemon::Removals>,
    },
    Job {
        space: Space,
        repository: Option<Repository>,
        settings: Effective,
        path: PathBuf,
        tmp_dir: Option<PathBuf>,
        removals: std::sync::Arc<dyn crate::daemon::Removals>,
    },
}

pub struct Provisions {
    pub ports: Vec<PortReservation>,
    pub directories: ProcessDirectories,
}

impl Agents {
    pub async fn joining_environment(
        &self,
        home: Home,
    ) -> Result<(Home, BTreeMap<String, OsString>, Vec<PortReservation>)> {
        let (caches, records) = (home.caches(), self.records.clone());
        let (home, provisions) = self
            .store
            .write(move |tx| {
                let provisions = home.provide(&tx.state(), &*records, (&caches, None))?;
                Ok((home, provisions))
            })
            .await?;
        let environment = home.environment(&provisions.ports, &provisions.directories);
        Ok((home, environment, provisions.ports))
    }

    /// Running there counts as the space's activity.
    pub async fn execution_home(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Home> {
        self.execution_home_in(daemon, id, None).await
    }

    pub(crate) async fn execution_home_in(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        worktree: Option<&WorktreeId>,
    ) -> Result<Home> {
        let space = match worktree {
            Some(worktree) => Ok(daemon.spaces().prepared_workspace(id, worktree).await?),
            None => daemon.spaces().space_by_id(id).await?.into_workspace(),
        };
        let home = match space {
            Ok(workspace) => {
                ensure!(
                    off_runtime::is_dir(&workspace.path).await?,
                    "workspace directory is missing"
                );
                daemon.lifecycles().verify_worktree(&workspace).await?;
                let settings = daemon.settings().workspace_settings(&workspace).await?;
                let repository = daemon
                    .repositories()
                    .repository(workspace.repository_id())
                    .await?;
                Home::Workspace {
                    workspace,
                    repository,
                    settings,
                }
            }
            Err(space) if space.task().is_some() => self.job_execution_home(daemon, space).await?,
            Err(chat) => self.chat_execution_home(daemon, chat).await?,
        };
        self.follow_up(daemon, FollowUps::call(Call::Touch(id.clone())))
            .await;
        Ok(home)
    }

    pub async fn chat_execution_home(&self, daemon: &dyn Daemon, chat: Space) -> Result<Home> {
        let path = self.chat_path(daemon, &chat).await?;
        ensure!(
            self.file_access
                .checked(&self.notifications, &path, off_runtime::is_dir(&path))
                .await?,
            "the directory of space {} is missing at {}",
            chat.name,
            path.display()
        );
        let repository = daemon.chats().chat_repository(&chat).await?;
        let tmp_dir = daemon.chats().chat_tmp_dir(repository.as_ref(), &chat)?;
        let settings = daemon.settings().space_settings(&chat.clone()).await?;
        Ok(Home::Chat {
            chat,
            repository,
            settings,
            path,
            tmp_dir,
            records: self.records.clone(),
            removals: self.removals.clone(),
        })
    }

    async fn job_execution_home(&self, daemon: &dyn Daemon, space: Space) -> Result<Home> {
        let path = (daemon.jobs().job_directory(&space.id).await)
            .with_context(|| format!("no claimed CI job runs in space {}", space.name))?;
        ensure!(
            off_runtime::is_dir(&path).await?,
            "the directory of CI job {} is missing at {}",
            space.name,
            path.display()
        );
        let repository = daemon.chats().chat_repository(&space).await?;
        let tmp_dir = daemon.chats().chat_tmp_dir(repository.as_ref(), &space)?;
        let settings = daemon.settings().space_settings(&space.clone()).await?;
        Ok(Home::Job {
            space,
            repository,
            settings,
            path,
            tmp_dir,
            removals: self.removals.clone(),
        })
    }

    /// It need not be the one the execution's space works in.
    pub(super) fn recorded_worktree_path(&self, id: &ExecutionId) -> Option<PathBuf> {
        let state = self.store.state();
        let recorded = shoal_store::executions::get(&state, id)?;
        let worktree = recorded.details.worktree_id.as_ref()?;
        shoal_store::spaces::worktree_row(&state, worktree).map(|row| row.path.clone())
    }

    pub async fn space_directory(&self, daemon: &dyn Daemon, space: &Space) -> Result<PathBuf> {
        if space.task().is_some()
            && let Some(directory) = daemon.jobs().job_directory(&space.id).await
        {
            return Ok(directory);
        }
        Ok(space.workdir.path().to_owned())
    }

    pub async fn chat_path(&self, daemon: &dyn Daemon, chat: &Space) -> Result<PathBuf> {
        daemon.chats().chat_checkout_path(chat).await
    }
}

impl Home {
    pub fn worktree_id(&self) -> Option<&WorktreeId> {
        match self {
            Self::Workspace { workspace, .. } => Some(&workspace.repository.worktree.id),
            Self::Chat { .. } | Self::Job { .. } => None,
        }
    }

    pub fn id(&self) -> &SpaceId {
        match self {
            Self::Workspace { workspace, .. } => &workspace.id,
            Self::Chat { chat: space, .. } | Self::Job { space, .. } => &space.id,
        }
    }

    pub fn plan_space(&self) -> ExecutionSpace {
        match self {
            Self::Workspace { workspace, .. } => workspace.into(),
            Self::Chat {
                chat: space, path, ..
            }
            | Self::Job { space, path, .. } => ExecutionSpace {
                id: space.id.clone(),
                number: space.number,
                worktree: None,
                path: path.clone(),
            },
        }
    }

    pub fn into_space(self) -> Space {
        match self {
            Self::Workspace { workspace, .. } => Space::from(workspace),
            Self::Chat { chat: space, .. } | Self::Job { space, .. } => space,
        }
    }

    pub fn caches(&self) -> BTreeMap<String, crate::config::repo::Cache> {
        match self {
            Self::Workspace { settings, .. }
            | Self::Chat { settings, .. }
            | Self::Job { settings, .. } => settings.caches.clone(),
        }
    }

    /// Runs in the transaction that records the execution. No agent starts
    /// while a move takes the space.
    pub fn reserve(
        &self,
        tx: &Write<'_>,
        records: &dyn crate::daemon::Records,
        kind: ExecutionKind,
        agent: bool,
        parent_execution: Option<&ExecutionId>,
    ) -> Result<()> {
        if agent {
            let state = tx.state();
            let moving = records.spaces().moving_spaces(&state);
            crate::moving::ensure_not_moving(&state, &moving, self.id())?;
        }
        match self {
            Self::Workspace { workspace, .. } => {
                kind.reserve(tx, records, workspace, parent_execution)
            }
            Self::Chat { chat, removals, .. } => {
                ensure!(
                    kind == ExecutionKind::Command && agent,
                    "a space without a worktree runs only its agent; run commands in one with a worktree"
                );
                ensure!(
                    shoal_store::spaces::is_chat(&tx.state(), &chat.id),
                    "the space was removed"
                );
                ensure!(
                    !removals.being_removed(&chat.id),
                    "the space is being removed"
                );
                ensure!(
                    shoal_store::executions::of_space(&tx.state(), &chat.id).is_empty(),
                    "space {} already runs its agent",
                    chat.name
                );
                Ok(())
            }
            Self::Job {
                space, removals, ..
            } => {
                ensure!(
                    kind == ExecutionKind::Command && !agent,
                    "the space of CI job {} runs only the job's runner",
                    space.name
                );
                ensure!(
                    shoal_store::spaces::exists(&tx.state(), &space.id),
                    "the space of CI job {} was removed",
                    space.name
                );
                ensure!(
                    !removals.being_removed(&space.id),
                    "the space of CI job {} is being removed",
                    space.name
                );
                ensure!(
                    shoal_store::executions::of_space(&tx.state(), &space.id).is_empty(),
                    "the runner of CI job {} runs already",
                    space.name
                );
                Ok(())
            }
        }
    }

    /// A chat's agent takes the chat's own token, which lasts as long as the
    /// chat.
    pub fn scope_token(&self, state: &State) -> Result<ScopeToken> {
        match self {
            Self::Workspace { .. } | Self::Job { .. } => Ok(ScopeToken::generate()),
            Self::Chat { chat, records, .. } => records
                .scope()
                .agent_token(state, &chat.id)
                .context("no such space"),
        }
    }

    pub fn provide(
        &self,
        state: &State,
        records: &dyn Records,
        (caches, claim): (
            &BTreeMap<String, crate::config::repo::Cache>,
            Option<&shoal_protocol::cache_claims::Claim>,
        ),
    ) -> Result<Provisions> {
        match self {
            Self::Workspace {
                workspace,
                repository,
                ..
            } => Ok(Provisions {
                ports: records.leases().workspace_ports(state, &workspace.id),
                directories: ProcessDirectories::prepare(repository, (caches, claim), workspace)?,
            }),
            Self::Chat {
                repository,
                tmp_dir,
                ..
            }
            | Self::Job {
                repository,
                tmp_dir,
                ..
            } => Ok(Provisions {
                ports: Vec::new(),
                directories: ProcessDirectories::of_chat(
                    repository.as_ref(),
                    (caches, claim),
                    tmp_dir.clone(),
                )?,
            }),
        }
    }

    pub fn settings(&self) -> &Effective {
        match self {
            Self::Workspace { settings, .. }
            | Self::Chat { settings, .. }
            | Self::Job { settings, .. } => settings,
        }
    }

    /// A chat gets no variables that name a worktree.
    pub fn environment(
        &self,
        ports: &[PortReservation],
        directories: &ProcessDirectories,
    ) -> BTreeMap<String, OsString> {
        match self {
            Self::Workspace {
                workspace,
                repository,
                settings,
            } => crate::env::render_configured_environment(
                &settings.env,
                workspace,
                Some(repository.display_name()),
                ports,
                &directories.caches,
                directories.tmp_dir.as_deref(),
            ),
            Self::Chat {
                chat: space,
                repository,
                settings,
                ..
            }
            | Self::Job {
                space,
                repository,
                settings,
                ..
            } => crate::env::render_configured_environment(
                &settings.env,
                space,
                repository.as_ref().map(Repository::display_name),
                ports,
                &directories.caches,
                directories.tmp_dir.as_deref(),
            ),
        }
    }
}
