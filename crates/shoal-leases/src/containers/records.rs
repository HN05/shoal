//! The recorded Compose project of each workspace.
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::transitions::Transition;

use shoal_protocol::containers::{ContainerProject, ContainerState};

shoal_store::lifecycle! {
    /// Where a workspace's Compose project stands. A new project is
    /// recorded `starting`.
    pub ContainerLifecycle(ContainerState) in container_projects.state by workspace_id: SpaceId {
        Starting => Running, Failed, Stopped;
        Running => Stopped;
        Failed => Starting, Stopped;
        Stopped => Starting;
    }
    schema = crate::SCHEMA;
}

/// A project as recorded, with whether setup started it for the
/// workspace's own agent, which takes it over when it starts.
#[derive(Debug, Clone)]
pub struct Recorded {
    pub project: ContainerProject,
    pub for_agent: bool,
}

const COLUMNS: &str =
    "workspace_id,project,runtime,compose,state,acquirer,acquirer_id,for_agent,reason,error";

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Recorded> {
    Ok(Recorded {
        project: ContainerProject {
            workspace_id: row.get("workspace_id")?,
            project: row.get("project")?,
            runtime: row.get("runtime")?,
            compose: row.get("compose")?,
            state: row.get("state")?,
            acquirer: crate::resources::row_acquirer(row)?,
            reason: row.get("reason")?,
            error: row.get("error")?,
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

/// Record the project `recorded`, which a release stopped, from whatever
/// state it may run in.
pub fn record_released(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let id = &recorded.project.workspace_id;
    let active = [
        ContainerState::Starting,
        ContainerState::Running,
        ContainerState::Failed,
    ];
    match ContainerLifecycle::transition(db, id, &active, ContainerState::Stopped)? {
        Transition::Moved => update(db, recorded),
        // Another path stopped or removed it, and keeps its holder.
        Transition::Stale(_) | Transition::Gone => Ok(()),
    }
}

/// Record the failed project of the workspace `id` stopped.
pub fn record_failed_stopped(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    let stopped = ContainerState::Stopped;
    match ContainerLifecycle::transition(db, id, &[ContainerState::Failed], stopped)? {
        Transition::Moved | Transition::Gone => Ok(()),
        Transition::Stale(state) if state == stopped => Ok(()),
        Transition::Stale(state) => {
            bail!("the failed containers became {state} while they stopped")
        }
    }
}

/// Record the new project `recorded` with its state.
fn insert(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let project = &recorded.project;
    db.execute(
        &format!(
            "INSERT INTO container_projects({COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
        ),
        params![
            project.workspace_id,
            project.project,
            project.runtime,
            project.compose,
            project.state,
            project.acquirer.kind(),
            project.acquirer.id(),
            recorded.for_agent,
            project.reason,
            project.error,
        ],
    )?;
    Ok(())
}

/// Write every column of `recorded` but the state, which its lifecycle
/// moves.
pub fn update(db: &Write<'_>, recorded: &Recorded) -> Result<()> {
    let project = &recorded.project;
    db.execute(
        "UPDATE container_projects SET project=?2,runtime=?3,compose=?4,acquirer=?5,
            acquirer_id=?6,for_agent=?7,reason=?8,error=?9
         WHERE workspace_id=?1",
        params![
            project.workspace_id,
            project.project,
            project.runtime,
            project.compose,
            project.acquirer.kind(),
            project.acquirer.id(),
            recorded.for_agent,
            project.reason,
            project.error,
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
