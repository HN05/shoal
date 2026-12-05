//! The recorded Compose project of each workspace.
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::transitions::Transition;

use shoal_protocol::acquirers::{Acquirer, AcquirerKind};
use shoal_protocol::containers::{ContainerProject, ContainerState};

shoal_store::lifecycle! {
    /// Where a workspace's Compose project stands. A new project is
    /// recorded `starting`.
    pub ContainerLifecycle(ContainerState) in container_projects.state by workspace_id: SpaceId {
        Starting => Running, Failed, Stopping;
        Running => Stopping;
        Failed => Starting, Stopping;
        Stopping => Starting, Stopped;
        Stopped => Starting;
    }
    schema = crate::SCHEMA;
}

shoal_store::stored_record! {
    /// What a project's row keeps beside the columns a constraint names.
    ProjectRecord(StoredProject) in container_projects.record;
    schema = crate::SCHEMA;
    samples = tests::projects();
}

/// The Compose file a project started from, the ID of the space or demo
/// that holds it, why it was acquired and why its last `compose up` failed.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct StoredProject {
    compose: String,
    acquirer_id: String,
    reason: Option<String>,
    error: Option<String>,
}

impl StoredProject {
    fn of(project: &ContainerProject) -> Json<ProjectRecord> {
        Json::new(Self {
            compose: project.compose.clone(),
            acquirer_id: project.acquirer.id().to_owned(),
            reason: project.reason.clone(),
            error: project.error.clone(),
        })
    }
}

/// A project as recorded, with whether setup started it for the
/// workspace's own agent, which takes it over when it starts.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub project: ContainerProject,
    pub for_agent: bool,
}

const COLUMNS: &str = "workspace_id,project,runtime,state,acquirer,for_agent,record";

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Recorded> {
    let stored = row.get::<_, Json<ProjectRecord>>("record")?.into_inner();
    let index = row.as_ref().column_index("acquirer")?;
    let kind: AcquirerKind = row.get(index)?;
    let acquirer = Acquirer::from_parts(kind, stored.acquirer_id).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })?;
    Ok(Recorded {
        project: ContainerProject {
            workspace_id: row.get("workspace_id")?,
            project: row.get("project")?,
            runtime: row.get("runtime")?,
            compose: stored.compose,
            state: row.get("state")?,
            acquirer,
            reason: stored.reason,
            error: stored.error,
        },
        for_agent: row.get("for_agent")?,
    })
}

/// The project of the workspace `id`.
pub fn find(db: &Connection, id: &SpaceId) -> Result<Option<Recorded>> {
    let query = format!("SELECT {COLUMNS} FROM container_projects WHERE workspace_id=?1");
    Ok(db.query_row(&query, [id], row).optional()?)
}

/// The projects of the workspace `owner`, or of every workspace.
pub fn list(db: &Connection, owner: Option<&SpaceId>) -> Result<Vec<Recorded>> {
    let query = format!(
        "SELECT {COLUMNS} FROM container_projects WHERE ?1 IS NULL OR workspace_id=?1
            ORDER BY workspace_id"
    );
    let mut statement = db.prepare(&query)?;
    let rows = statement.query_map([owner], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Record `recorded` as starting, in place of a project that does not run,
/// or as the workspace's first.
pub fn record_starting(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let id = &recorded.project.workspace_id;
    let idle = [
        ContainerState::Starting,
        ContainerState::Stopping,
        ContainerState::Stopped,
        ContainerState::Failed,
    ];
    match ContainerLifecycle::transition(db, id, &idle, ContainerState::Starting)? {
        Transition::Moved => update(db, recorded),
        Transition::Gone => insert(db, recorded),
        Transition::Stale(state) => {
            bail!("the containers are {state} now; acquire them again")
        }
    }
}

/// Record how `compose up` ended for the starting project `recorded`, as
/// its state says.
pub fn record_started(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let (id, state) = (&recorded.project.workspace_id, recorded.project.state);
    match ContainerLifecycle::transition(db, id, &[ContainerState::Starting], state)? {
        Transition::Moved => update(db, recorded),
        Transition::Stale(state) => {
            bail!("the containers became {state} while they started")
        }
        Transition::Gone => bail!("the containers were removed while they started"),
    }
}

/// Record who holds the running project `recorded` now.
pub fn record_renewed(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let id = &recorded.project.workspace_id;
    let running = ContainerState::Running;
    match ContainerLifecycle::transition(db, id, &[running], running)? {
        Transition::Moved => update(db, recorded),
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
    let id = &recorded.project.workspace_id;
    let active = [
        ContainerState::Starting,
        ContainerState::Running,
        ContainerState::Stopping,
        ContainerState::Failed,
    ];
    match ContainerLifecycle::transition(db, id, &active, ContainerState::Stopping)? {
        Transition::Moved => update(db, recorded),
        Transition::Stale(state) => bail!("the containers are {state} now"),
        Transition::Gone => bail!("the containers were removed"),
    }
}

/// Record the stopping project `recorded` stopped, once `compose stop`
/// finished.
pub fn record_stopped(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let id = &recorded.project.workspace_id;
    let stopping = ContainerState::Stopping;
    match ContainerLifecycle::transition(db, id, &[stopping], ContainerState::Stopped)? {
        Transition::Moved => update(db, recorded),
        Transition::Stale(state) => {
            bail!("the containers became {state} while they stopped")
        }
        Transition::Gone => bail!("the containers were removed while they stopped"),
    }
}

/// Record the new project `recorded` with its state.
fn insert(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let project = &recorded.project;
    db.execute(
        &format!("INSERT INTO container_projects({COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7)"),
        params![
            project.workspace_id,
            project.project,
            project.runtime,
            project.state,
            project.acquirer.kind(),
            recorded.for_agent,
            StoredProject::of(project),
        ],
    )?;
    Ok(())
}

/// Write every column of `recorded` but the state, which its lifecycle
/// moves.
pub fn update(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let project = &recorded.project;
    db.execute(
        "UPDATE container_projects SET project=?2,runtime=?3,acquirer=?4,for_agent=?5,record=?6
         WHERE workspace_id=?1",
        params![
            project.workspace_id,
            project.project,
            project.runtime,
            project.acquirer.kind(),
            recorded.for_agent,
            StoredProject::of(project),
        ],
    )?;
    Ok(())
}

/// Forget the project of the workspace `id`, once `compose down` removed it.
pub fn delete(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    db.execute("DELETE FROM container_projects WHERE workspace_id=?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests;
