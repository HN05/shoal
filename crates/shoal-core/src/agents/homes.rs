use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};

use super::{TypedPrompts, agent_integration, args, delivery};
use crate::{
    agent::Agent,
    config::{Effective, templates},
    model::{Repository, Space},
    paths::Paths,
    subject::IssueFields,
};
use shoal_ids::space_ids::SpaceId;

/// Where a space's agent works.
#[derive(Clone, Copy)]
pub struct AgentHome<'a> {
    pub space: &'a Space,
    pub repository: Option<&'a Repository>,
}

impl<'a> AgentHome<'a> {
    pub fn id(self) -> &'a SpaceId {
        &self.space.id
    }

    pub fn path(self) -> &'a Path {
        self.space.workdir.path()
    }

    pub fn place(
        self,
        settings: &Effective,
        name: &Agent,
        typed_prompts: TypedPrompts,
    ) -> templates::Place<'a> {
        templates::Place {
            space: self.space,
            repo: self.repository.map(Repository::display_name),
            delivery: delivery(agent_integration(settings, name), typed_prompts),
        }
    }

    pub fn system(
        self,
        (settings, typed_prompts): (&Effective, TypedPrompts),
        name: &Agent,
        mode: &crate::config::modes::ModeName,
    ) -> Result<String> {
        let issue = IssueFields::linked(&self.space.links);
        let place = self.place(settings, name, typed_prompts);
        templates::system(settings, mode, place, issue.as_ref())
    }

    /// The directories, among those of the repositories `registered` on
    /// this machine, in which the agent here works in workspaces: its
    /// repository's, or every one's for a space without a repository, which
    /// coordinates across them. Each is resolved as agents compare paths.
    pub fn workspaces_dirs(self, registered: &[Repository]) -> Result<Vec<PathBuf>> {
        let repositories: Vec<&Repository> = match self.space.repository_id() {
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
        let mut args = args::space_args(settings, name, self.space.into())?;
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
        args::space_dirs(settings, name, paths, self.space, &extra)
    }

    /// The worktrees its space has access to besides where its agent works.
    fn read_dirs(self) -> impl Iterator<Item = PathBuf> + 'a {
        (self.space.accesses_elsewhere())
            .map(|access| &access.worktree)
            .map(|worktree| {
                std::fs::canonicalize(&worktree.path).unwrap_or_else(|_| worktree.path.clone())
            })
    }
}

pub struct HomeRecords {
    pub space: Space,
    pub repository: Option<Repository>,
}

impl HomeRecords {
    pub fn home(&self) -> AgentHome<'_> {
        AgentHome {
            space: &self.space,
            repository: self.repository.as_ref(),
        }
    }
}
