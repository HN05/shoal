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

/// Where a space's executions run.
pub struct Home {
    space: Space,
    repository: Option<Repository>,
    settings: Effective,
    /// The worktree, the checkout, `root_dir` or the CI job's directory.
    path: PathBuf,
    tmp_dir: Option<PathBuf>,
    records: std::sync::Arc<dyn Records>,
    /// A registration must not race them.
    removals: std::sync::Arc<dyn crate::daemon::Removals>,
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
        let caches = home.caches();
        let (home, provisions) = self
            .store
            .write(move |tx| {
                let provisions = home.provide(&tx.state(), (&caches, None))?;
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
            Some(worktree) => daemon
                .spaces()
                .prepared_workspace(id, worktree)
                .await?
                .into(),
            None => daemon.spaces().space_by_id(id).await?,
        };
        let home = self.home_of(daemon, space).await?;
        self.follow_up(daemon, FollowUps::call(Call::Touch(id.clone())))
            .await;
        Ok(home)
    }

    pub async fn home_of(&self, daemon: &dyn Daemon, space: Space) -> Result<Home> {
        let path = self.present_directory(daemon, &space).await?;
        let settings = daemon.settings().space_settings(&space).await?;
        let repository = daemon.chats().space_repository(&space).await?;
        let tmp_dir = daemon.chats().space_tmp_dir(repository.as_ref(), &space)?;
        Ok(Home {
            space,
            repository,
            settings,
            path,
            tmp_dir,
            records: self.records.clone(),
            removals: self.removals.clone(),
        })
    }

    /// The directory that `space` runs in, refusing a missing one and a
    /// worktree replaced by another.
    async fn present_directory(&self, daemon: &dyn Daemon, space: &Space) -> Result<PathBuf> {
        let (name, missing) = (&space.name, "is missing at");
        if let Some(workspace) = space.to_workspace() {
            ensure!(
                off_runtime::is_dir(&workspace.path).await?,
                "workspace directory is missing"
            );
            daemon.lifecycles().verify_worktree(&workspace).await?;
            return Ok(workspace.repository.worktree.path);
        }
        if space.task().is_some() {
            let path = (daemon.jobs().job_directory(&space.id).await)
                .with_context(|| format!("no claimed CI job runs in space {name}"))?;
            ensure!(
                off_runtime::is_dir(&path).await?,
                "the directory of CI job {name} {missing} {}",
                path.display()
            );
            return Ok(path);
        }
        let path = daemon.chats().checkout_path(space).await?;
        ensure!(
            self.file_access
                .checked(&self.notifications, &path, off_runtime::is_dir(&path))
                .await?,
            "the directory of space {name} {missing} {}",
            path.display()
        );
        Ok(path)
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
}

impl Home {
    pub fn worktree_id(&self) -> Option<&WorktreeId> {
        self.space.worktree().map(|worktree| &worktree.id)
    }

    pub fn id(&self) -> &SpaceId {
        &self.space.id
    }

    pub fn plan_space(&self) -> ExecutionSpace {
        ExecutionSpace {
            path: self.path.clone(),
            ..ExecutionSpace::from(&self.space)
        }
    }

    pub fn into_space(self) -> Space {
        self.space
    }

    pub fn caches(&self) -> BTreeMap<String, crate::config::repo::Cache> {
        self.settings.caches.clone()
    }

    /// Runs in the transaction that records the execution. No agent starts
    /// while a move takes the space.
    pub fn reserve(
        &self,
        tx: &Write<'_>,
        kind: ExecutionKind,
        agent: bool,
        parent_execution: Option<&ExecutionId>,
    ) -> Result<()> {
        if agent {
            let state = tx.state();
            let moving = self.records.spaces().moving_spaces(&state);
            crate::moving::ensure_not_moving(&state, &moving, self.id())?;
        }
        match self.worktree_id() {
            Some(worktree) => {
                let place = (&self.space.id, worktree);
                kind.reserve(tx, &*self.records, place, parent_execution)
            }
            None => self.reserve_only_execution(&tx.state(), kind, agent),
        }
    }

    /// A space without a worktree runs one execution: its CI job's runner,
    /// or its agent.
    fn reserve_only_execution(
        &self,
        state: &State,
        kind: ExecutionKind,
        agent: bool,
    ) -> Result<()> {
        let Space { id, name, .. } = &self.space;
        let job = self.space.task().is_some();
        let (subject, runs) = match job {
            true => (format!("the space of CI job {name}"), "the job's runner"),
            false => (format!("space {name}"), "its agent"),
        };
        ensure!(
            kind == ExecutionKind::Command && agent != job,
            "{subject} has no worktree and runs only {runs}; run commands in a space with a worktree"
        );
        ensure!(
            shoal_store::spaces::lacks_worktree(state, id),
            "{subject} was removed or works in a worktree now"
        );
        ensure!(
            !self.removals.being_removed(id),
            "{subject} is being removed"
        );
        ensure!(
            shoal_store::executions::of_space(state, id).is_empty(),
            "{subject} already runs {runs}"
        );
        Ok(())
    }

    /// The agent of a space without a worktree takes the space's own token,
    /// which lasts as long as the space.
    pub fn scope_token(&self, state: &State) -> Result<ScopeToken> {
        if self.space.worktree().is_some() || self.space.task().is_some() {
            return Ok(ScopeToken::generate());
        }
        (self.records.scope().agent_token(state, self.id())).context("no such space")
    }

    pub fn provide(
        &self,
        state: &State,
        (caches, claim): (
            &BTreeMap<String, crate::config::repo::Cache>,
            Option<&shoal_protocol::cache_claims::Claim>,
        ),
    ) -> Result<Provisions> {
        let ports = match self.space.worktree() {
            Some(_) => self.records.leases().workspace_ports(state, self.id()),
            None => Vec::new(),
        };
        let directories = ProcessDirectories::prepare(
            self.repository.as_ref(),
            (caches, claim),
            self.worktree_id(),
            self.tmp_dir.clone(),
        )?;
        Ok(Provisions { ports, directories })
    }

    pub fn settings(&self) -> &Effective {
        &self.settings
    }

    /// Without a worktree, it has no variables that name one.
    pub fn environment(
        &self,
        ports: &[PortReservation],
        directories: &ProcessDirectories,
    ) -> BTreeMap<String, OsString> {
        crate::env::render_configured_environment(
            &self.settings.env,
            &self.space,
            self.repository.as_ref().map(Repository::display_name),
            ports,
            &directories.caches,
            directories.tmp_dir.as_deref(),
        )
    }
}
