//! Each project is recorded before any `compose` call, so Shoal never
//! touches a project it has no record of.
mod automatic;
mod compose;
mod engine;
mod jobs;
pub mod records;
mod seeds;
mod stats;

use std::path::Path;

use anyhow::{Context, Result, bail};
use futures_util::{StreamExt, stream};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use compose::Compose;
use records::Recorded;
pub use shoal_daemon_base::containers::ContainerUsage;

use crate::{
    Leases,
    acquired_leases::{Acquired, ExpectedHolder, Held},
    allocation::Allocation,
    callers::Caller,
    daemon::Daemon,
    log,
    model::{PortSuggestion, Workspace},
    ports::{self, PortRequest},
    protocol::Body,
};
use shoal_protocol::approvals::ApprovalRequest;
use shoal_protocol::{
    acquirers::Acquirer,
    containers::{
        ContainerCatalog, ContainerOverview, ContainerProject, ContainerRuntime, ContainerState,
        Containers,
    },
    space_names::SpaceSelector,
};

pub enum ContainerAcquisition {
    Started(Box<Containers>),
    Approval(Box<ApprovalRequest>),
    Suggested(PortSuggestion),
}

impl ContainerAcquisition {
    pub fn into_body(self) -> Body {
        match self {
            Self::Started(containers) => Body::Containers(containers),
            Self::Approval(request) => Body::ApprovalRequest(request),
            Self::Suggested(suggestion) => Body::PortSuggestion(suggestion),
        }
    }
}

const PROJECTS_LISTED_AT_ONCE: usize = 4;

struct Starter {
    acquirer: Acquirer,
    for_agent: bool,
    /// An agent's start takes over a project another agent holds, whose
    /// release may not have run yet.
    agent_start: bool,
    reason: Option<String>,
}

impl Leases {
    pub(crate) fn container_leases(&self) -> Vec<Acquired> {
        let recorded = records::list(&self.store.state(), None);
        (recorded.into_iter())
            .filter(|recorded| recorded.project.state.active())
            .map(|recorded| Acquired {
                workspace: recorded.project.workspace_id,
                acquirer: recorded.project.acquirer,
                held: Held::Containers,
            })
            .collect()
    }

    pub async fn container_catalog(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<ContainerCatalog> {
        let workspace = daemon.spaces().workspace(selector).await?;
        let config = self.config.current();
        let settings = (daemon.settings().settings(&config, &workspace).await?)
            .into_settings()
            .containers;
        let (runtime, unavailable) = match compose::find_runtime(config.machine.containers.runtime)
        {
            Ok(runtime) => (Some(runtime), None),
            Err(error) => (
                config.machine.containers.runtime,
                Some(format!("{error:#}")),
            ),
        };
        Ok(ContainerCatalog {
            compose: settings.compose,
            ports: settings.ports,
            start: settings.start,
            runtime,
            unavailable,
        })
    }

    pub async fn container_overview(
        &self,
        daemon: &dyn Daemon,
        selector: Option<&SpaceSelector>,
    ) -> Result<ContainerOverview> {
        let owner = self.workspace_filter(daemon, selector).await?;
        let projects = self.described_projects(daemon, owner.as_ref()).await;
        Ok(ContainerOverview { projects })
    }

    /// The recorded projects of `owner`, or of every workspace, each with
    /// the services its runtime lists.
    pub async fn described_projects(
        &self,
        daemon: &dyn Daemon,
        owner: Option<&SpaceId>,
    ) -> Vec<Containers> {
        stream::iter(self.container_projects(owner))
            .map(|project| self.describe_containers(daemon, project))
            .buffered(PROJECTS_LISTED_AT_ONCE)
            .collect()
            .await
    }

    pub fn container_projects(&self, owner: Option<&SpaceId>) -> Vec<ContainerProject> {
        let recorded = records::list(&self.store.state(), owner);
        recorded
            .into_iter()
            .map(|recorded| recorded.project)
            .collect()
    }

    pub fn container_project(&self, id: &SpaceId) -> Option<Recorded> {
        records::find(&self.store.state(), id)
    }

    pub async fn acquire_containers(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        reason: Option<String>,
        caller: &Caller,
    ) -> Result<ContainerAcquisition> {
        let workspace = daemon.spaces().workspace(selector).await?;
        daemon.spaces().touch(&workspace.id).await;
        let starter = Starter {
            acquirer: self.acquirer(daemon, caller).await,
            for_agent: false,
            agent_start: false,
            reason,
        };
        self.start_containers(daemon, &workspace, starter, caller)
            .await
    }

    async fn start_containers(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        starter: Starter,
        caller: &Caller,
    ) -> Result<ContainerAcquisition> {
        let _gate = self.gates.lock_containers(&workspace.id).await;
        let workspace = &daemon.spaces().workspace_by_id(&workspace.id).await?;
        let config = self.config.current();
        let settings = (daemon.settings().settings(&config, workspace).await?)
            .into_settings()
            .containers;
        let compose = configured_compose(workspace, settings.compose)?;
        crate::ensure_ready(workspace)?;
        if let Err(pending) = self
            .reserve_ports(daemon, workspace, settings.ports, caller)
            .await?
        {
            return Ok(pending);
        }
        let recorded = self.container_project(&workspace.id);
        let project = match recorded {
            Some(running) if running.project.state == ContainerState::Running => {
                self.renew_containers(running, starter).await?
            }
            recorded => {
                // A project keeps the runtime that started it.
                let runtime = match recorded {
                    Some(recorded) => recorded.project.runtime,
                    None => compose::find_runtime(config.machine.containers.runtime)?,
                };
                let starting = starting_project(workspace, compose, runtime, starter);
                self.run_project(workspace, starting).await?
            }
        };
        Ok(ContainerAcquisition::Started(Box::new(
            self.describe_containers(daemon, project).await,
        )))
    }

    async fn run_project(
        &self,
        workspace: &Workspace,
        mut recorded: Recorded,
    ) -> Result<ContainerProject> {
        // The record comes first, so whatever `up` leaves has one.
        (self.record_containers(&recorded, records::record_starting)).await?;
        let worktree = Some(workspace.path.as_path());
        let up = self.compose(&recorded.project, worktree).await?.up().await;
        recorded.project.state = match &up {
            Ok(()) => ContainerState::Running,
            Err(_) => ContainerState::Failed,
        };
        recorded.project.error = up.as_ref().err().map(|error| format!("{error:#}"));
        (self.record_containers(&recorded, records::record_started)).await?;
        up.with_context(|| format!("the containers of {} did not start", workspace.name))?;
        self.containers_started.notify_one();
        Ok(recorded.project)
    }

    async fn reserve_ports(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        names: Vec<String>,
        caller: &Caller,
    ) -> Result<Result<(), ContainerAcquisition>> {
        let selector = SpaceSelector::id(&workspace.id);
        for name in names {
            let request = PortRequest::default();
            let pending = match self
                .acquire_port(daemon, &selector, name, request, caller)
                .await?
            {
                ports::Acquisition::Allocation(Allocation::Granted(_)) => continue,
                ports::Acquisition::Allocation(Allocation::Approval(request)) => {
                    ContainerAcquisition::Approval(request)
                }
                ports::Acquisition::Allocation(Allocation::Busy(message)) => bail!(message),
                ports::Acquisition::Suggested(suggestion) => {
                    ContainerAcquisition::Suggested(suggestion)
                }
            };
            return Ok(Err(pending));
        }
        Ok(Ok(()))
    }

    async fn renew_containers(
        &self,
        mut recorded: Recorded,
        starter: Starter,
    ) -> Result<ContainerProject> {
        let (acquirer, for_agent) = holder_after(&recorded, &starter);
        recorded.project.reason = starter.reason.or(recorded.project.reason);
        recorded.project.acquirer = acquirer;
        recorded.for_agent = for_agent;
        (self.record_containers(&recorded, records::record_renewed)).await?;
        Ok(recorded.project)
    }

    pub async fn release_containers(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<()> {
        self.release_containers_held_by(daemon, selector, None)
            .await
            .map(drop)
    }

    /// Stops nothing when `holder` names an acquirer the project no longer
    /// has, as when the user took over an agent's project since its release
    /// was decided. Only a release without `holder`, which someone asked
    /// for, counts as activity.
    pub(crate) async fn release_containers_held_by(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        holder: Option<&ExpectedHolder>,
    ) -> Result<bool> {
        let id = daemon.spaces().workspace(selector).await?.id;
        let _gate = self.gates.lock_containers(&id).await;
        let workspace = daemon.spaces().workspace_by_id(&id).await?;
        crate::ensure_ready(&workspace)?;
        if holder.is_none() {
            daemon.spaces().touch(&workspace.id).await;
        }
        let recorded = self.container_project(&workspace.id);
        let active = (recorded.as_ref()).filter(|recorded| recorded.project.state.active());
        let found = active.map(|recorded| &recorded.project.acquirer);
        if let Some(holder) = holder
            && !holder.holds(&self.store.state(), &*self.records, found)
        {
            return Ok(false);
        }
        let recorded = recorded.with_context(|| format!("{} has no containers", workspace.name))?;
        if recorded.project.state == ContainerState::Stopped {
            return Ok(false);
        }
        let released = |recorded: &mut Recorded| {
            recorded.project.acquirer = Acquirer::User;
            recorded.for_agent = false;
        };
        (self.stop_project(recorded, &workspace.path, released)).await?;
        Ok(true)
    }

    /// The project is recorded as stopping before `compose stop` runs.
    async fn stop_project(
        &self,
        mut recorded: Recorded,
        worktree: &Path,
        stopped: impl FnOnce(&mut Recorded),
    ) -> Result<()> {
        recorded.project.state = ContainerState::Stopping;
        let compose = self.compose(&recorded.project, Some(worktree)).await?;
        (self.record_containers(&recorded, records::record_stopping)).await?;
        compose.stop().await?;
        recorded.project.state = ContainerState::Stopped;
        stopped(&mut recorded);
        (self.record_containers(&recorded, records::record_stopped)).await
    }

    /// Falls back to the project's name alone, so a deleted worktree or a
    /// broken Compose file still removes it. A failure keeps the record, and
    /// with it the workspace.
    pub async fn remove_containers(&self, workspace: &Workspace) -> Result<()> {
        let _gate = self.gates.lock_containers(&workspace.id).await;
        let Some(recorded) = self.container_project(&workspace.id) else {
            return Ok(());
        };
        let compose = (self.compose(&recorded.project, Some(&workspace.path))).await?;
        (compose.down().await).with_context(|| {
            format!(
                "the containers of {} were not removed; retaining it",
                workspace.name
            )
        })?;
        let id = workspace.id.clone();
        (self.store)
            .write(move |tx| {
                records::delete(tx, &id);
                Ok(())
            })
            .await
    }

    /// No release can stop these services while setup's failure leaves the
    /// workspace unready. A stop that fails is only logged, and removal
    /// still takes the project down.
    async fn stop_failed_containers(&self, daemon: &dyn Daemon, workspace: &SpaceId) {
        let _gate = self.gates.lock_containers(workspace).await;
        let stopped = async {
            let Some(recorded) = self.container_project(workspace) else {
                return Ok(());
            };
            if recorded.project.state != ContainerState::Failed {
                return Ok(());
            }
            let worktree = daemon
                .spaces()
                .workspace_by_id(workspace)
                .await?
                .repository
                .worktree
                .path;
            self.stop_project(recorded, &worktree, |_| {}).await
        };
        if let Err(error) = stopped.await {
            log!("the failed containers of {workspace} were not stopped: {error:#}");
        }
    }

    pub async fn give_containers_to_user(&self, workspace: &SpaceId) -> Result<()> {
        let _gate = self.gates.lock_containers(workspace).await;
        if let Some(mut recorded) = self.container_project(workspace) {
            recorded.project.acquirer = Acquirer::User;
            recorded.for_agent = false;
            let update = |tx: &Write<'_>, recorded: &Recorded| {
                records::update(tx, recorded);
                Ok(())
            };
            (self.record_containers(&recorded, update)).await?;
        }
        Ok(())
    }

    async fn compose<'a>(
        &self,
        project: &'a ContainerProject,
        worktree: Option<&'a Path>,
    ) -> Result<Compose<'a>> {
        let ports = self.reserved_ports(Some(&project.workspace_id));
        Ok(Compose::at(project, worktree, ports, self.config.inherited()).await)
    }

    async fn record_containers(
        &self,
        recorded: &Recorded,
        record: fn(&Write<'_>, &Recorded) -> Result<()>,
    ) -> Result<()> {
        let recorded = recorded.clone();
        self.store.write(move |tx| record(tx, &recorded)).await
    }

    async fn describe_containers(
        &self,
        daemon: &dyn Daemon,
        project: ContainerProject,
    ) -> Containers {
        let workspace = daemon.spaces().workspace_by_id(&project.workspace_id).await;
        let worktree = workspace
            .as_ref()
            .ok()
            .map(|workspace| workspace.path.as_path());
        let listed = async { self.compose(&project, worktree).await?.services().await };
        let (services, services_error) = match listed.await {
            Ok(services) => (services, None),
            Err(error) => (Vec::new(), Some(format!("{error:#}"))),
        };
        Containers {
            project,
            services,
            services_error,
        }
    }
}

/// A project held by an earlier agent whose release may not have run goes to
/// the agent that starts.
fn holder_after(recorded: &Recorded, starter: &Starter) -> (Acquirer, bool) {
    let held_by_agent = matches!(recorded.project.acquirer, Acquirer::Agent { .. });
    let takes_over = starter.agent_start && held_by_agent;
    match recorded.for_agent || starter.for_agent || takes_over {
        true => (starter.acquirer.clone(), starter.for_agent),
        false => (
            recorded.project.acquirer.renewed_by(&starter.acquirer),
            false,
        ),
    }
}

fn configured_compose(workspace: &Workspace, compose: Option<String>) -> Result<String> {
    compose.with_context(|| {
        format!(
            "the repository of {} configures no containers; set [containers] compose",
            workspace.name
        )
    })
}

fn starting_project(
    workspace: &Workspace,
    compose: String,
    runtime: ContainerRuntime,
    starter: Starter,
) -> Recorded {
    Recorded {
        project: ContainerProject {
            workspace_id: workspace.id.clone(),
            project: compose::project_name(&workspace.id),
            runtime,
            compose,
            state: ContainerState::Starting,
            acquirer: starter.acquirer,
            reason: starter.reason,
            error: None,
        },
        for_agent: starter.for_agent,
    }
}

#[cfg(test)]
mod tests;
