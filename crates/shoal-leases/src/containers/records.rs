//! The store's record of each workspace's Compose project.
use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, Lifecycle, OnRemove, Reference};
use shoal_store::transitions::Transition;
use shoal_store::{Key, State, Write};

use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::containers::{ContainerProject, ContainerRuntime, ContainerState};

shoal_store::stored_record! {
    /// A workspace's Compose project, which goes with the workspace.
    pub(crate) ProjectKind(StoredProject) kind container_projects {
        const REFERENCES: &'static [Reference<StoredProject>] = &[Reference::kind::<shoal_store::workspace_records::WorkspaceKind>("workspace",
            |project| Some(Key::new(project.workspace_id.as_str())),
            OnRemove::Cascade,
        )];
        const UNIQUE: &'static [Index<StoredProject>] = &[BY_PROJECT];
        const LIFECYCLE: Option<Lifecycle<StoredProject>> = Some(Lifecycle {
            field: "state",
            state: |project| project.state.as_str(),
            moves: &[
                (STARTING.as_str(), RUNNING.as_str()),
                (STARTING.as_str(), FAILED.as_str()),
                (STARTING.as_str(), STOPPING.as_str()),
                (RUNNING.as_str(), STOPPING.as_str()),
                (FAILED.as_str(), STARTING.as_str()),
                (FAILED.as_str(), STOPPING.as_str()),
                (STOPPING.as_str(), STARTING.as_str()),
                (STOPPING.as_str(), STOPPED.as_str()),
                (STOPPED.as_str(), STARTING.as_str()),
            ],
        });

        fn key(project: &StoredProject) -> Key {
            Key::new(project.workspace_id.as_str())
        }

        fn space(project: &StoredProject) -> Option<SpaceId> {
            Some(project.workspace_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ProjectWriter;
    samples = tests::projects();
}

const STARTING: ContainerState = ContainerState::Starting;
const RUNNING: ContainerState = ContainerState::Running;
const FAILED: ContainerState = ContainerState::Failed;
const STOPPING: ContainerState = ContainerState::Stopping;
const STOPPED: ContainerState = ContainerState::Stopped;

/// The workspace whose project has each Compose name, of which there is one
/// at most.
const BY_PROJECT: Index<StoredProject> = Index {
    name: "by_project",
    key: |project| Some(Key::new(project.project.as_str())),
};

/// A project as its record keeps it: a [`ContainerProject`], with whether
/// setup started it for the workspace's own agent.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredProject {
    workspace_id: SpaceId,
    project: String,
    runtime: ContainerRuntime,
    state: ContainerState,
    acquirer: Acquirer,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    for_agent: bool,
    /// The Compose file it started from.
    compose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    /// Why its last `compose up` failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl StoredProject {
    fn of(recorded: &Recorded) -> Self {
        let ContainerProject {
            workspace_id,
            project,
            runtime,
            compose,
            state,
            acquirer,
            reason,
            error,
        } = recorded.project.clone();
        Self {
            workspace_id,
            project,
            runtime,
            state,
            acquirer,
            for_agent: recorded.for_agent,
            compose,
            reason,
            error,
        }
    }

    fn recorded(&self) -> Recorded {
        Recorded {
            project: ContainerProject {
                workspace_id: self.workspace_id.clone(),
                project: self.project.clone(),
                runtime: self.runtime,
                compose: self.compose.clone(),
                state: self.state,
                acquirer: self.acquirer.clone(),
                reason: self.reason.clone(),
                error: self.error.clone(),
            },
            for_agent: self.for_agent,
        }
    }
}

/// A project as recorded, with whether setup started it for the
/// workspace's own agent, which takes it over when it starts.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub project: ContainerProject,
    pub for_agent: bool,
}

/// The project of the workspace `id`.
pub fn find(state: &State, id: &SpaceId) -> Option<Recorded> {
    (state.get::<ProjectKind>(&Key::new(id.as_str()))).map(StoredProject::recorded)
}

/// The projects of the workspace `owner`, or of every workspace, by
/// workspace.
pub fn list(state: &State, owner: Option<&SpaceId>) -> Vec<Recorded> {
    match owner {
        Some(owner) => find(state, owner).into_iter().collect(),
        None => {
            let mut projects: Vec<Recorded> = (state.all::<ProjectKind>())
                .map(StoredProject::recorded)
                .collect();
            projects.sort_by(|a, b| a.project.workspace_id.cmp(&b.project.workspace_id));
            projects
        }
    }
}

/// The state of each workspace's project.
pub(crate) fn states(state: &State) -> impl Iterator<Item = (&SpaceId, ContainerState)> {
    (state.all::<ProjectKind>()).map(|project| (&project.workspace_id, project.state))
}

/// Record `recorded` as starting, in place of a project that does not run,
/// or as the workspace's first.
pub fn record_starting(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let idle = [
        ContainerState::Starting,
        ContainerState::Stopping,
        ContainerState::Stopped,
        ContainerState::Failed,
    ];
    match transition(db, recorded, &idle) {
        Transition::Moved | Transition::Gone => {
            put(db, recorded, ContainerState::Starting);
            Ok(())
        }
        Transition::Stale(state) => {
            bail!("the containers are {state} now; acquire them again")
        }
    }
}

/// Record how `compose up` ended for the starting project `recorded`, as
/// its state says.
pub fn record_started(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    match transition(db, recorded, &[ContainerState::Starting]) {
        Transition::Moved => {
            put(db, recorded, recorded.project.state);
            Ok(())
        }
        Transition::Stale(state) => {
            bail!("the containers became {state} while they started")
        }
        Transition::Gone => bail!("the containers were removed while they started"),
    }
}

/// Record who holds the running project `recorded` now.
pub fn record_renewed(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    match transition(db, recorded, &[ContainerState::Running]) {
        Transition::Moved => {
            put(db, recorded, ContainerState::Running);
            Ok(())
        }
        Transition::Stale(state) => {
            bail!("the containers are {state} now; acquire them again")
        }
        Transition::Gone => bail!("the containers were removed"),
    }
}

/// Record the project `recorded` stopping, before `compose stop` runs, so
/// a stop that a restart cuts off leaves a project the next start runs
/// again.
pub fn record_stopping(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let active = [
        ContainerState::Starting,
        ContainerState::Running,
        ContainerState::Stopping,
        ContainerState::Failed,
    ];
    match transition(db, recorded, &active) {
        Transition::Moved => {
            put(db, recorded, ContainerState::Stopping);
            Ok(())
        }
        Transition::Stale(state) => bail!("the containers are {state} now"),
        Transition::Gone => bail!("the containers were removed"),
    }
}

/// Record the stopping project `recorded` stopped, once `compose stop`
/// finished.
pub fn record_stopped(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    match transition(db, recorded, &[ContainerState::Stopping]) {
        Transition::Moved => {
            put(db, recorded, ContainerState::Stopped);
            Ok(())
        }
        Transition::Stale(state) => {
            bail!("the containers became {state} while they stopped")
        }
        Transition::Gone => bail!("the containers were removed while they stopped"),
    }
}

/// Whether the project `recorded` replaces is in one of `from`: moved
/// when it is, stale in another state, gone when there is none.
fn transition(
    tx: &Write<'_>,
    recorded: &Recorded,
    from: &[ContainerState],
) -> Transition<ContainerState> {
    match find(&tx.state(), &recorded.project.workspace_id) {
        Some(current) if from.contains(&current.project.state) => Transition::Moved,
        Some(current) => Transition::Stale(current.project.state),
        None => Transition::Gone,
    }
}

/// Write `recorded` as the project of its workspace, in the state the
/// store holds, which only the lifecycle's writers move.
pub fn update(tx: &Write<'_>, recorded: &Recorded) {
    if let Some(current) = find(&tx.state(), &recorded.project.workspace_id) {
        put(tx, recorded, current.project.state);
    }
}

/// Write `recorded` as the project of its workspace in `state`, which the
/// store checks against the one the write began with.
fn put(tx: &Write<'_>, recorded: &Recorded, state: ContainerState) {
    let project = StoredProject {
        state,
        ..StoredProject::of(recorded)
    };
    tx.put(&ProjectWriter::new(), project);
}

/// Forget the project of the workspace `id`, once `compose down` removed it.
pub fn delete(tx: &Write<'_>, id: &SpaceId) {
    tx.remove(&ProjectWriter::new(), &Key::new(id.as_str()));
}

#[cfg(test)]
mod tests;
