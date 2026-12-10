use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};

use super::{agent_integration, args, delivery};
use crate::{
    agent::Agent,
    config::{Effective, modes::ModeName, permissions::PermissionsConfig, templates},
    env::Environment,
    model::{ChatHome, Repository, Space, SpaceLinks, Workspace},
    named_commands,
    paths::Paths,
    subject::IssueFields,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_refs::CommitId;

#[derive(Clone, Copy)]
pub enum AgentHome<'a> {
    Workspace(&'a Workspace),
    Chat {
        chat: &'a Space,
        home: ChatHome<'a>,
        repo: Option<&'a str>,
    },
}

impl<'a> From<&'a Workspace> for AgentHome<'a> {
    fn from(workspace: &'a Workspace) -> Self {
        Self::Workspace(workspace)
    }
}

impl<'a> AgentHome<'a> {
    pub fn id(self) -> &'a SpaceId {
        match self {
            Self::Workspace(workspace) => &workspace.id,
            Self::Chat { chat, .. } => &chat.id,
        }
    }

    pub fn path(self) -> &'a Path {
        match self {
            Self::Workspace(workspace) => &workspace.path,
            Self::Chat { home, .. } => home.path(),
        }
    }

    fn links(self) -> &'a SpaceLinks {
        match self {
            Self::Workspace(workspace) => &workspace.links,
            Self::Chat { chat, .. } => &chat.links,
        }
    }

    pub fn place(
        self,
        settings: &Effective,
        name: &Agent,
        env: &Environment,
    ) -> templates::Place<'a> {
        let delivery = delivery(agent_integration(settings, name), settings, env);
        match self {
            Self::Workspace(workspace) => templates::Place::Workspace {
                workspace,
                delivery,
            },
            Self::Chat { chat, home, repo } => templates::Place::Chat {
                repo,
                home,
                delivery,
                accesses: &chat.accesses,
            },
        }
    }

    pub fn system(
        self,
        (settings, env): (&Effective, &Environment),
        name: &Agent,
        mode: &crate::config::modes::ModeName,
    ) -> Result<String> {
        let issue = IssueFields::linked(self.links());
        let place = self.place(settings, name, env);
        templates::system(settings, mode, place, issue.as_ref())
    }

    fn space(self) -> super::AgentSpace<'a> {
        match self {
            Self::Workspace(workspace) => workspace.into(),
            Self::Chat { .. } => super::AgentSpace::Chat,
        }
    }

    fn repository_id(self) -> Option<&'a RepositoryId> {
        match self {
            Self::Workspace(workspace) => Some(workspace.repository_id()),
            Self::Chat { chat, .. } => chat.repository_id(),
        }
    }

    /// The directories, among those of the repositories `registered` on
    /// this machine, in which the agent here works in workspaces: its
    /// repository's, or every one's for a chat without a repository, which
    /// coordinates across them. Each is resolved as agents compare paths.
    pub fn workspaces_dirs(self, registered: &[Repository]) -> Result<Vec<PathBuf>> {
        let repositories: Vec<&Repository> = match self.repository_id() {
            Some(id) => vec![
                (registered.iter())
                    .find(|repository| repository.id == *id)
                    .context("the space's repository is missing")?,
            ],
            None => registered.iter().collect(),
        };
        Ok(repositories
            .into_iter()
            .map(|repository| {
                let directory = &repository.workspaces_dir;
                std::fs::canonicalize(directory).unwrap_or_else(|_| directory.clone())
            })
            .collect())
    }

    pub fn args(
        self,
        settings: &Effective,
        name: &Agent,
        paths: &Paths,
        workspaces_dirs: &[PathBuf],
    ) -> Result<Vec<OsString>> {
        let mut args = args::space_args(settings, name, self.space())?;
        let directories = self.dirs(settings, name, paths, workspaces_dirs);
        args.extend(args::add_dir_args(settings, name, &directories));
        Ok(args)
    }

    /// The other working directories agent `name` may use here, as the
    /// user's home and config directory `paths` names resolve the configured
    /// ones: `workspaces_dirs`, which [`Self::workspaces_dirs`] gives, among
    /// them, so it works in the workspaces there, the worktrees its space
    /// reads, and the global config's directory where its mode administers
    /// Shoal.
    pub fn dirs(
        self,
        settings: &Effective,
        name: &Agent,
        paths: &Paths,
        workspaces_dirs: &[PathBuf],
    ) -> Vec<PathBuf> {
        let (mode, narrowing) = self.mode();
        let extra: Vec<PathBuf> = (workspaces_dirs.iter().cloned())
            .chain(self.read_dirs())
            .chain(args::config_dir(
                settings,
                (mode, narrowing),
                &paths.config_home,
            ))
            .collect();
        match self {
            Self::Workspace(_) => args::dirs(settings, name, &paths.home, &extra),
            Self::Chat { chat, .. } => args::chat_dirs(settings, name, &paths.home, chat, &extra),
        }
    }

    /// The mode its agent works in, with the permissions given to it.
    fn mode(self) -> (Option<&'a ModeName>, &'a PermissionsConfig) {
        match self {
            Self::Workspace(workspace) => (workspace.mode.as_ref(), &workspace.narrowing),
            Self::Chat { chat, .. } => (chat.mode.as_ref(), &chat.narrowing),
        }
    }

    /// The worktrees its space has access to besides where its agent works.
    fn read_dirs(self) -> impl Iterator<Item = PathBuf> + 'a {
        let (accesses, workdir) = match self {
            Self::Workspace(workspace) => (&workspace.accesses, &workspace.workdir),
            Self::Chat { chat, .. } => (&chat.accesses, &chat.workdir),
        };
        (accesses.iter())
            .map(|access| &access.worktree)
            .filter(move |worktree| workdir.worktree().is_none_or(|own| own.id != worktree.id))
            .map(|worktree| {
                std::fs::canonicalize(&worktree.path).unwrap_or_else(|_| worktree.path.clone())
            })
    }

    /// `name`'s command among `commands` here, with `fields` beside the
    /// space's own placeholders: a workspace's, with its `diff_base` when the
    /// command uses it, or a chat's `{path}`.
    pub fn expand(
        self,
        commands: &named_commands::Commands,
        name: &str,
        args: Vec<OsString>,
        fields: &[(&str, &OsStr)],
        diff_base: Option<&CommitId>,
    ) -> Result<Vec<OsString>> {
        match self {
            Self::Workspace(workspace) => named_commands::expand_with_fields(
                commands, name, workspace, args, fields, diff_base,
            ),
            Self::Chat { home, .. } => {
                let argv =
                    (commands.get(name)).with_context(|| format!("unknown command {name:?}"))?;
                let mut all = vec![("{path}", home.path().as_os_str())];
                all.extend_from_slice(fields);
                named_commands::substitute_outside_workspace(name, argv, &all, args)
            }
        }
    }
}

pub enum HomeRecords {
    Workspace(Workspace),
    Chat {
        chat: Space,
        repository: Option<Repository>,
    },
}

impl HomeRecords {
    pub fn home(&self) -> Result<AgentHome<'_>> {
        Ok(match self {
            Self::Workspace(workspace) => AgentHome::Workspace(workspace),
            Self::Chat { chat, repository } => {
                let home = match (repository, chat.workdir.root_dir()) {
                    (Some(repository), _) => ChatHome::Checkout(repository),
                    (None, Some(root)) => ChatHome::Root(root),
                    (None, None) => anyhow::bail!("chat {} has no home", chat.name),
                };
                AgentHome::Chat {
                    chat,
                    home,
                    repo: repository.as_ref().map(Repository::display_name),
                }
            }
        })
    }
}
