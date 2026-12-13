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
    pub(crate) ProjectKind(StoredProject) kind container_projects {
        const REFERENCES: &'static [Reference<StoredProject>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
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

const BY_PROJECT: Index<StoredProject> = Index {
    name: "by_project",
    key: |project| Some(Key::new(project.project.as_str())),
};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredProject {
    workspace_id: SpaceId,
    project: String,
    runtime: ContainerRuntime,
    state: ContainerState,
    acquirer: Acquirer,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    for_agent: bool,
    compose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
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

#[derive(Debug, Clone)]
pub struct Recorded {
    pub project: ContainerProject,
    pub for_agent: bool,
}

pub fn find(state: &State, id: &SpaceId) -> Option<Recorded> {
    (state.get::<ProjectKind>(&Key::new(id.as_str()))).map(StoredProject::recorded)
}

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

pub(crate) fn states(state: &State) -> impl Iterator<Item = (&SpaceId, ContainerState)> {
    (state.all::<ProjectKind>()).map(|project| (&project.workspace_id, project.state))
}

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

/// Call this before `compose stop` runs, so a stop that a restart cuts off
/// leaves a project the next start runs again.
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

/// Keeps the state the store holds, which only the lifecycle's writers move.
pub fn update(tx: &Write<'_>, recorded: &Recorded) {
    if let Some(current) = find(&tx.state(), &recorded.project.workspace_id) {
        put(tx, recorded, current.project.state);
    }
}

fn put(tx: &Write<'_>, recorded: &Recorded, state: ContainerState) {
    let project = StoredProject {
        state,
        ..StoredProject::of(recorded)
    };
    tx.put(&ProjectWriter::new(), project);
}

pub fn delete(tx: &Write<'_>, id: &SpaceId) {
    tx.remove(&ProjectWriter::new(), &Key::new(id.as_str()));
}

#[cfg(test)]
mod tests;
