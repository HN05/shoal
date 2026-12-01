//! The store's record of each demo with the execution that runs it.
use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Launch, Preset, Running, Scheme, validate_name};
use shoal_protocol::sessions::Origin;
use shoal_protocol::space_names::SpaceName;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::starts::Step;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// How a demo was launched, as its row keeps it beside its name.
    LaunchRecord(StoredLaunch) in demos.record;
    samples = tests::launches();
}

/// What a demo's row keeps as JSON of its [`Launch`]: each field no column
/// holds.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredLaunch {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scheme: Option<Scheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    viewer_command: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    environment: BTreeMap<String, String>,
    #[serde(flatten)]
    origin: Origin,
}

impl StoredLaunch {
    fn of(launch: &Launch) -> Self {
        let Launch {
            id,
            name: _,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            origin,
        } = launch.clone();
        Self {
            id,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            origin,
        }
    }

    /// The launch of the demo named `name`.
    fn launch(self, name: String) -> Launch {
        let Self {
            id,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            origin,
        } = self;
        Launch {
            id,
            name,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            origin,
        }
    }
}

/// Whether execution `execution` runs a demo.
pub fn runs_demo(db: &Connection, execution: &ExecutionId) -> Result<bool> {
    shoal_store::exists(db, "SELECT 1 FROM demos WHERE execution_id=?1", [execution])
}

/// Resolve a demo's place before deleting the execution cascades its record.
pub fn execution_launch(db: &Connection, execution: &ExecutionId) -> Result<Option<Launch>> {
    let launch = db
        .query_row(
            "SELECT name,record FROM demos WHERE execution_id=?1",
            [execution],
            |row| {
                Ok(row
                    .get::<_, Json<LaunchRecord>>(1)?
                    .into_inner()
                    .launch(row.get(0)?))
            },
        )
        .optional()?;
    Ok(launch)
}

/// The workspace and launch of the demo `execution` runs, while its
/// command has not started.
pub(crate) fn unrun_launch(
    db: &Connection,
    execution: &ExecutionId,
) -> Result<Option<(SpaceId, Launch)>> {
    let launch = db
        .query_row(
            "SELECT workspace_id,name,record FROM demos WHERE execution_id=?1 AND has_run=0",
            [execution],
            |row| {
                let launch = row.get::<_, Json<LaunchRecord>>(2)?.into_inner();
                Ok((row.get(0)?, launch.launch(row.get(1)?)))
            },
        )
        .optional()?;
    Ok(launch)
}

/// Record `launch` as the demo `execution` runs, in the transaction that
/// registers the execution. A record lasts as long as its execution, so a
/// name still recorded belongs to a demo that runs or is stopping. A start
/// of another launch that claims the name refuses it too, and so does its
/// own start unless it places the demo, so a wrapper whose start ended never
/// runs.
pub fn record(
    tx: &Write<'_>,
    execution: &ExecutionId,
    workspace: &SpaceId,
    launch: &Launch,
) -> Result<()> {
    validate_name(&launch.name)?;
    let taken = shoal_store::exists(
        tx,
        "SELECT 1 FROM demos WHERE workspace_id=?1 AND name=?2",
        params![workspace, launch.name],
    )?;
    ensure!(
        !taken,
        "demo {} is already running; stop it before starting another",
        launch.name
    );
    let claimed = shoal_store::exists(
        tx,
        "SELECT 1 FROM demo_starts
         WHERE workspace_id=?1 AND name=?2 AND launch_id<>?3 AND state IN (?4,?5)",
        params![
            workspace,
            launch.name,
            launch.id,
            Step::Replacing,
            Step::Placing
        ],
    )?;
    ensure!(
        !claimed,
        "another start of demo {} took its place",
        launch.name
    );
    let ended = shoal_store::exists(
        tx,
        "SELECT 1 FROM demo_starts WHERE launch_id=?1 AND state<>?2",
        params![launch.id, Step::Placing],
    )?;
    ensure!(!ended, "the start of demo {} ended already", launch.name);
    tx.execute(
        "INSERT INTO demos(execution_id,workspace_id,name,started_at,record) VALUES (?1,?2,?3,?4,?5)",
        params![
            execution,
            workspace,
            launch.name,
            UnixTime::now(),
            Json::<LaunchRecord>::new(StoredLaunch::of(launch))
        ],
    )?;
    Ok(())
}

/// A demo as its record keeps it.
pub(crate) struct Recorded {
    pub workspace_id: SpaceId,
    pub execution_id: ExecutionId,
    pub started_at: UnixTime,
    pub launch: Launch,
    pub has_run: bool,
}

impl Recorded {
    /// The demo as it runs in the workspace named `workspace`.
    pub(crate) fn running(self, workspace: SpaceName) -> Running {
        let Self {
            workspace_id,
            execution_id,
            started_at,
            launch,
            has_run,
        } = self;
        Running {
            workspace_id,
            workspace,
            execution_id,
            started_at,
            has_run,
            kind: launch.kind(),
            url: launch.url(),
            viewer: None,
            launch,
            machine: None,
        }
    }
}

/// The demos of `workspace`, or of every workspace.
pub(crate) fn list(db: &Connection, workspace: Option<&SpaceId>) -> Result<Vec<Recorded>> {
    let mut statement = db.prepare(
        "SELECT workspace_id,execution_id,started_at,name,record,has_run
         FROM demos WHERE ?1 IS NULL OR workspace_id=?1",
    )?;
    let rows = statement.query_map([workspace], |row| {
        let stored: Json<LaunchRecord> = row.get("record")?;
        Ok(Recorded {
            workspace_id: row.get("workspace_id")?,
            execution_id: row.get("execution_id")?,
            started_at: row.get("started_at")?,
            launch: stored.into_inner().launch(row.get("name")?),
            has_run: row.get("has_run")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Note in the transaction registering an execution's child that its demo,
/// if it runs one, has started its command.
pub fn mark_run(tx: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    tx.execute(
        "UPDATE demos SET has_run=1 WHERE execution_id=?1",
        [execution],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
