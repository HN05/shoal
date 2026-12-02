//! A workspace a start creates without an agent, as `shoal create` asks:
//! placed as a launch's new workspace is, or the existing workspace that has
//! the branch it names, reopened.
use crate::Spaces;
use crate::daemon::Daemon;
use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Result, bail, ensure};
use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

use super::{
    shape::Shape,
    space::{Follows, Placed, PlacedHome, Placement},
};
use crate::{
    config::modes::ModeName,
    model::SpaceKind,
    protocol::operations::{StartedWorkspace, WorkspaceStart},
    scope::Caller,
};
use shoal_core::launches;

impl Spaces {
    /// A new workspace goes below the space the launch names, else below
    /// `below`. Only a parent the launch names refuses the existing
    /// workspace of the branch it names.
    pub async fn create_placed_workspace(
        &self,
        daemon: &Arc<dyn Daemon>,
        mut launch: Launch,
        (below, env): (Option<SpaceSelector>, Option<BTreeMap<String, String>>),
        caller: &Caller,
    ) -> Result<StartedWorkspace> {
        ensure_creates(&launch)?;
        launches::ensure_copy_fits(&launch)?;
        self.launch_given_spaces(&**daemon, &mut launch, caller)
            .await?;
        self.select_launch_spaces(&**daemon, &mut launch).await?;
        self.settle_launch_run(&**daemon, &mut launch, caller)
            .await?;
        let run = launches::run::settled_run(&launch).cloned();
        launch.setup_env = env;
        self.default_repository(&**daemon, &mut launch, below.as_ref())
            .await?;
        let shape = Shape {
            kind: SpaceKind::Workspace,
            mode: ModeName::DEFAULT,
            repository: true,
        };
        let placement = match self
            .workspace_placement(&**daemon, &launch, &shape, caller)
            .await?
        {
            Placed::New(placement) => placement,
            Placed::Worker(worker) => self.reopened_placement(&worker).await?,
            Placed::Chat(..) => bail!(
                "a workspace starts on a branch; name it with --branch, an issue, a PR, branch or CI run link of a branch, or a copy"
            ),
        };
        if !reopens(&placement) {
            launch.parent = launch.parent.or(below);
            (self.ensure_issue_workspace_moves(&**daemon, &placement, launch.parent.as_ref()))
                .await?;
        }
        let follows = Follows {
            agent: None,
            blockers: Vec::new(),
            unfollowed: false,
        };
        let started = self.start_placed(daemon, launch, placement, follows, caller);
        let mut started = started.await?.into_workspace()?;
        let created = (&started.workspace.id, &mut started.warnings);
        (self.link_launch_run(&**daemon, run, created, caller)).await;
        Ok(started)
    }

    /// Used when the launch names no repository: that of the space it goes
    /// below, else that of `below`, where a child goes.
    async fn default_repository(
        &self,
        daemon: &dyn Daemon,
        launch: &mut Launch,
        below: Option<&SpaceSelector>,
    ) -> Result<()> {
        let names = launches::names_repository(launch)?;
        let Some(parent) = launch.parent.as_ref().or(below).filter(|_| !names) else {
            return Ok(());
        };
        let repository = self.parent_repository(daemon, parent).await?.registered();
        launch.repository = repository.map(|id| id.to_string());
        Ok(())
    }

    /// Refuses to reopen the workspace that links the placement's issue below
    /// `parent` when `parent` is that workspace or below it, which the tree
    /// would refuse without naming the issue.
    async fn ensure_issue_workspace_moves(
        &self,
        daemon: &dyn Daemon,
        placement: &Placement,
        parent: Option<&SpaceSelector>,
    ) -> Result<()> {
        let Some(issue) = &placement.issue else {
            return Ok(());
        };
        let Some(workspace) = self.reopened_branch_owner(daemon, placement).await? else {
            return Ok(());
        };
        let Some(parent) = self.parent_space_id(daemon, parent).await? else {
            return Ok(());
        };
        ensure!(
            !self.within_subtree(&workspace.id, &parent).await?,
            "workspace {} ({}) already links issue {}, and the creation would reopen it below itself; pass --branch to create a new workspace for the issue",
            workspace.number,
            workspace.name,
            issue.url
        );
        Ok(())
    }

    /// The workspace on the existing branch the placement opens.
    async fn reopened_branch_owner(
        &self,
        daemon: &dyn Daemon,
        placement: &Placement,
    ) -> Result<Option<crate::model::Workspace>> {
        let PlacedHome::Workspace(repository, opening) = &placement.home else {
            return Ok(None);
        };
        let WorkspaceStart::Branch(branch) = &opening.start else {
            return Ok(None);
        };
        let repo = (daemon.repositories())
            .repository(crate::repository::Selector::from(repository.clone()))
            .await?;
        self.opening_owner(daemon, &repo, branch).await
    }

    async fn reopened_placement(&self, worker: &Launch) -> Result<Placement> {
        let Some(SpaceChoice::Space(selector)) = &worker.in_workspace else {
            bail!("the launch names no workspace");
        };
        let workspace = self.workspace(selector).await?;
        let opening = crate::start_plan::Opening {
            start: WorkspaceStart::Workspace(selector.clone()),
            base: None,
            path: None,
            git_profile: None,
            options: Default::default(),
            pr: None,
            files: None,
        };
        Ok(Placement {
            home: PlacedHome::Workspace(workspace.repository().clone(), opening),
            issue: None,
        })
    }
}

/// A reopened workspace keeps its place.
fn reopens(placement: &Placement) -> bool {
    matches!(
        &placement.home,
        PlacedHome::Workspace(_, opening) if matches!(opening.start, WorkspaceStart::Workspace(_))
    )
}

/// Refuses what only an agent's start takes: a creation starts none.
fn ensure_creates(launch: &Launch) -> Result<()> {
    let agent_flags = [
        ("--agent", launch.agent.is_some()),
        ("--mode", launch.mode.is_some()),
        ("--model", !launch.model.is_empty()),
        ("--fork", launch.fork.is_some()),
        ("--permission", !launch.permissions.is_empty()),
        ("--add-blocker", !launch.blockers.is_empty()),
        ("--now", launch.now),
        ("--here", launch.here),
        ("--in", launch.in_workspace.is_some()),
        ("--replace", launch.replace),
        ("a task", !launch.task.is_empty() || launch.prompt.is_some()),
        ("a setup", launch.setup.is_some()),
    ];
    match agent_flags.iter().find(|(_, set)| *set) {
        Some((flag, _)) => {
            bail!(
                "{flag} applies to an agent, which a creation starts none of; `shoal start` starts one"
            )
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests;
