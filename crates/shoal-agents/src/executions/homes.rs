//! What an execution takes from the space it runs in, whose records differ by
//! kind. Registration asks nothing else of a space's kind.
use anyhow::{Context as _, Result, ensure};
use rusqlite::Connection;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::scope_tokens::ScopeToken;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::Write;
use std::{collections::BTreeMap, ffi::OsString, path::PathBuf};

use super::{ExecutionKind, ExecutionKindExt, ProcessDirectories};
use crate::Agents;
use crate::config::Effective;
use crate::daemon::Daemon;
use crate::fsutil::off_runtime;
use crate::model::ExecutionSpace;
use crate::model::PortReservation;
use crate::model::Repository;
use crate::model::Space;
use crate::model::Workspace;
use shoal_store;

/// The space an execution registers in, read and checked for its plan.
pub enum Home {
    Workspace {
        workspace: Workspace,
        repository: Repository,
        settings: Effective,
    },
    Chat {
        chat: Space,
        /// Its repository's registered checkout; none for a chat without
        /// one.
        repository: Option<Repository>,
        /// Its repository's settings, or the global config's alone.
        settings: Effective,
        /// The directory its agent runs in.
        path: PathBuf,
        /// Its temporary directory, created when missing.
        tmp_dir: Option<PathBuf>,
        /// The records it reads in the transaction that registers it.
        records: std::sync::Arc<dyn crate::daemon::Records>,
        /// The removals under way, which its registration must not race.
        removals: std::sync::Arc<dyn crate::daemon::Removals>,
    },
}

/// What an execution's plan reads from its space in the transaction that
/// records it.
pub struct Provisions {
    pub ports: Vec<PortReservation>,
    pub directories: ProcessDirectories,
}

impl Agents {
    /// What the space `home` gives a process that joins one of its
    /// executions, as it gives a new execution's command: its configured
    /// environment, and the ports it reserved.
    pub async fn joining_environment(
        &self,
        home: Home,
    ) -> Result<(Home, BTreeMap<String, OsString>, Vec<PortReservation>)> {
        let caches = home.caches();
        let (home, provisions) = self
            .store
            .write(move |tx| {
                let provisions = home.provide(tx, &caches)?;
                Ok((home, provisions))
            })
            .await?;
        let environment = home.environment(&provisions.ports, &provisions.directories);
        Ok((home, environment, provisions.ports))
    }

    /// The space `id` as a place to run an execution: a workspace whose
    /// worktree is there and verified to be its own, or a chat whose home
    /// is there. Running there counts as the space's activity.
    pub async fn execution_home(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Home> {
        let space = daemon.spaces().space_by_id(id).await?;
        let home = match space.into_workspace() {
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
            Err(chat) => self.chat_execution_home(daemon, chat).await?,
        };
        daemon.spaces().touch(id).await;
        Ok(home)
    }

    /// The chat `chat` as a place to run its agent, or a process an
    /// external caller starts there: its home, which must be there, its
    /// settings and its temporary directory.
    pub async fn chat_execution_home(&self, daemon: &dyn Daemon, chat: Space) -> Result<Home> {
        let path = self.chat_path(daemon, &chat).await?;
        ensure!(
            self.file_access
                .checked(&self.notifications, &path, off_runtime::is_dir(&path))
                .await?,
            "the directory of chat {} is missing at {}",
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

    /// The directory the agents of `space` run in, which tells their
    /// processes apart: a workspace's worktree, or a chat's directory,
    /// whether or not a chat could run in the worktree there now.
    pub async fn space_directory(&self, space: &Space) -> Result<PathBuf> {
        Ok(space.workdir.path().to_owned())
    }

    /// The directory the agent of `chat` runs in: the worktree of the
    /// workspace it runs in, once a chat may run there, else its checkout
    /// or `root_dir`.
    pub async fn chat_path(&self, daemon: &dyn Daemon, chat: &Space) -> Result<PathBuf> {
        match chat.workdir.workspace() {
            Some(workspace) => {
                let selector = SpaceSelector::id(&workspace.id);
                Ok(daemon
                    .chats()
                    .chat_workspace(&selector)
                    .await?
                    .repository
                    .worktree
                    .path)
            }
            None => daemon.chats().chat_checkout_path(chat).await,
        }
    }
}

impl Home {
    pub fn id(&self) -> &SpaceId {
        match self {
            Self::Workspace { workspace, .. } => &workspace.id,
            Self::Chat { chat, .. } => &chat.id,
        }
    }

    /// The space as the execution's plan names it.
    pub fn plan_space(&self) -> ExecutionSpace {
        match self {
            Self::Workspace { workspace, .. } => workspace.into(),
            Self::Chat { chat, path, .. } => ExecutionSpace {
                id: chat.id.clone(),
                number: chat.number,
                worktree: None,
                path: path.clone(),
            },
        }
    }

    /// The space as the execution's connection keeps it.
    pub fn into_space(self) -> Space {
        match self {
            Self::Workspace { workspace, .. } => Space::from(workspace),
            Self::Chat { chat, .. } => chat,
        }
    }

    /// The caches the space's settings configure for the execution's
    /// processes.
    pub fn caches(&self) -> BTreeMap<String, crate::config::repo::Cache> {
        match self {
            Self::Workspace { settings, .. } | Self::Chat { settings, .. } => {
                settings.caches.clone()
            }
        }
    }

    /// Apply the lifecycle checks of an execution of `kind` in the space,
    /// in the transaction that records it: a workspace's kind decides them,
    /// while a chat runs only its one agent, as `agent` says it is, and
    /// none while a removal holds it. No agent starts while a move takes
    /// the space.
    pub fn reserve(
        &self,
        tx: &Write<'_>,
        records: &dyn crate::daemon::Records,
        kind: ExecutionKind,
        agent: bool,
        parent_execution: Option<&ExecutionId>,
    ) -> Result<()> {
        if agent {
            shoal_store::ensure_space_not_moving(tx, self.id())?;
        }
        match self {
            Self::Workspace { workspace, .. } => {
                kind.reserve(tx, records, &workspace.id, parent_execution)
            }
            Self::Chat { chat, removals, .. } => {
                ensure!(
                    kind == ExecutionKind::Command && agent,
                    "a chat runs only its agent; run commands in a workspace"
                );
                ensure!(
                    shoal_store::spaces::is_chat(tx, &chat.id)?,
                    "the chat was removed"
                );
                ensure!(
                    !removals.being_removed(&chat.id),
                    "the chat is being removed"
                );
                ensure!(
                    !shoal_store::exists(
                        tx,
                        "SELECT 1 FROM executions WHERE space_id=?1",
                        [&chat.id]
                    )?,
                    "chat {} already runs its agent",
                    chat.name
                );
                Ok(())
            }
        }
    }

    /// The scope token a new execution's processes carry, read in the
    /// transaction that records it: a new one for a workspace's, and for a
    /// chat's agent the chat's own, which lasts as long as the chat.
    pub fn scope_token(&self, tx: &Connection) -> Result<ScopeToken> {
        match self {
            Self::Workspace { .. } => Ok(ScopeToken::generate()),
            Self::Chat { chat, records, .. } => records
                .scope()
                .agent_token(tx, &chat.id)?
                .context("no such chat"),
        }
    }

    /// What an execution's plan reads from the space in the transaction
    /// that records it: the workspace's ports, and the directories its
    /// processes use, created when missing; a chat reserves no ports.
    pub fn provide(
        &self,
        tx: &Connection,
        caches: &BTreeMap<String, crate::config::repo::Cache>,
    ) -> Result<Provisions> {
        match self {
            Self::Workspace {
                workspace,
                repository,
                ..
            } => Ok(Provisions {
                ports: shoal_store::ports(tx, Some(&workspace.id))?,
                directories: ProcessDirectories::prepare(repository, caches, &workspace.id)?,
            }),
            Self::Chat {
                repository,
                tmp_dir,
                ..
            } => Ok(Provisions {
                ports: Vec::new(),
                directories: ProcessDirectories::of_chat(
                    repository.as_ref(),
                    caches,
                    tmp_dir.clone(),
                )?,
            }),
        }
    }

    /// The settings of the space, as its config layers resolve them.
    pub fn settings(&self) -> &Effective {
        match self {
            Self::Workspace { settings, .. } | Self::Chat { settings, .. } => settings,
        }
    }

    /// The environment the space gives the execution's processes: its
    /// configured `[env]` with its ports and directories, a chat's without
    /// the variables that name a worktree.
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
                chat,
                repository,
                settings,
                ..
            } => crate::env::render_configured_environment(
                &settings.env,
                chat,
                repository.as_ref().map(Repository::display_name),
                ports,
                &directories.caches,
                directories.tmp_dir.as_deref(),
            ),
        }
    }
}
