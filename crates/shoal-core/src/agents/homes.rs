//! Where an agent runs, a workspace or a chat in its home, and what its
//! command takes from there: the placeholders its configured command fills
//! in, the place its mode's rules describe, and Shoal's arguments.
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};

use super::{agent_integration, args, delivery};
use crate::{
    agent::Agent,
    config::{Effective, templates},
    env::Environment,
    model::{ChatHome, Repository, Space, SpaceLinks, Workspace},
    named_commands,
    paths::Paths,
    subject::IssueFields,
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_refs::CommitId;

/// The space an agent runs in.
#[derive(Clone, Copy)]
pub enum AgentHome<'a> {
    Workspace(&'a Workspace),
    /// A chat running in `home`, about the repository named `repo`, or
    /// without one.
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

    /// The place agent `name`'s rules describe, which receives its updates
    /// as its integration and `settings` allow when the process that
    /// inherited `env` launches it.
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
                reads: &chat.reads,
            },
        }
    }

    /// The system text of `mode` for agent `name` here, launched by the
    /// process that inherited `env`, with the fields of the issue the space
    /// links.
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

    /// The repository the space belongs to; none for a chat without a
    /// repository.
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

    /// What agent `name` runs with here besides its instructions, prompt and
    /// forwarded arguments: Shoal's hooks, its MCP servers and the other
    /// working directories [`Self::dirs`] gives it.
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
    /// them, so it works in the workspaces there, and the worktrees its
    /// space reads.
    pub fn dirs(
        self,
        settings: &Effective,
        name: &Agent,
        paths: &Paths,
        workspaces_dirs: &[PathBuf],
    ) -> Vec<PathBuf> {
        let extra: Vec<PathBuf> = (workspaces_dirs.iter().cloned())
            .chain(self.read_dirs())
            .collect();
        match self {
            Self::Workspace(_) => args::dirs(settings, name, &paths.home, &extra),
            Self::Chat { chat, .. } => args::chat_dirs(settings, name, paths, chat, &extra),
        }
    }

    /// The worktrees the space reads, each resolved as agents compare paths.
    fn read_dirs(self) -> impl Iterator<Item = PathBuf> + 'a {
        let reads = match self {
            Self::Workspace(workspace) => &workspace.reads,
            Self::Chat { chat, .. } => &chat.reads,
        };
        (reads.iter())
            .map(|read| std::fs::canonicalize(&read.path).unwrap_or_else(|_| read.path.clone()))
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

/// The records of a space an agent runs in as the daemon has them now,
/// which an [`AgentHome`] borrows: a workspace's, or a chat's with its
/// repository.
pub enum HomeRecords {
    Workspace(Workspace),
    Chat {
        chat: Space,
        repository: Option<Repository>,
    },
}

impl HomeRecords {
    /// The space as an agent there sees it.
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
