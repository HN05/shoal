//! The store's record of each demo with the execution that runs it.
use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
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
    /// What core's triggers journal of a demo's launch beside its name.
    JournaledRecord(Journaled) in demos.record;
    samples = tests::journaled();
}

shoal_store::stored_record! {
    /// The rest of a demo's launch, with when the demo started.
    LaunchRecord(StoredLaunch) in demo_launches.record;
    schema = crate::SCHEMA;
    samples = tests::launches();
}

/// What a demo's core row keeps of its [`Launch`]: what the journal reads
/// when the demo starts and stops.
#[derive(Serialize, Deserialize, JsonSchema)]
struct Journaled {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    environment: BTreeMap<String, String>,
}

/// What a demo's row in the demos schema keeps: each field of its
/// [`Launch`] that neither a column nor [`Journaled`] holds, and when it
/// started.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredLaunch {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scheme: Option<Scheme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    viewer_command: Option<Vec<String>>,
    started_at: UnixTime,
    #[serde(flatten)]
    origin: Origin,
}

/// The records of `launch`, which started at `started_at`.
fn stored(launch: &Launch, started_at: UnixTime) -> (Journaled, StoredLaunch) {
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
    let journaled = Journaled {
        preset,
        environment,
    };
    let stored = StoredLaunch {
        id,
        open,
        scheme,
        viewer_command,
        started_at,
        origin,
    };
    (journaled, stored)
}

/// The launch of the demo named `name` whose rows keep `journaled` and
/// `stored`.
fn launch(name: String, journaled: Journaled, stored: StoredLaunch) -> Launch {
    let Journaled {
        preset,
        environment,
    } = journaled;
    let StoredLaunch {
        id,
        open,
        scheme,
        viewer_command,
        started_at: _,
        origin,
    } = stored;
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

/// Each demo with its launch.
const DEMOS: &str = "SELECT demos.workspace_id,demos.execution_id,demos.name,demos.has_run,
        demos.record AS journaled,demo_launches.record AS launch
    FROM demos JOIN demo_launches ON demo_launches.execution_id=demos.execution_id";

/// Whether execution `execution` runs a demo.
pub fn runs_demo(db: &Connection, execution: &ExecutionId) -> Result<bool> {
    shoal_store::exists(db, "SELECT 1 FROM demos WHERE execution_id=?1", [execution])
}

/// Resolve a demo's place before deleting the execution cascades its record.
pub fn execution_launch(db: &Connection, execution: &ExecutionId) -> Result<Option<Launch>> {
    let demo = db
        .query_row(
            &format!("{DEMOS} WHERE demos.execution_id=?1"),
            [execution],
            recorded,
        )
        .optional()?;
    Ok(demo.map(|demo| demo.launch))
}

/// The workspace and launch of the demo `execution` runs, while its
/// command has not started.
pub(crate) fn unrun_launch(
    db: &Connection,
    execution: &ExecutionId,
) -> Result<Option<(SpaceId, Launch)>> {
    let demo = db
        .query_row(
            &format!("{DEMOS} WHERE demos.execution_id=?1 AND demos.has_run=0"),
            [execution],
            recorded,
        )
        .optional()?;
    Ok(demo.map(|demo| (demo.workspace_id, demo.launch)))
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
         WHERE workspace_id=?1 AND name=?2 AND launch_id<>?3 AND state=?4",
        params![workspace, launch.name, launch.id, Step::Placing],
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
    let (journaled, stored) = stored(launch, UnixTime::now());
    tx.execute(
        "INSERT INTO demos(execution_id,workspace_id,name,record) VALUES (?1,?2,?3,?4)",
        params![
            execution,
            workspace,
            launch.name,
            Json::<JournaledRecord>::new(journaled)
        ],
    )?;
    tx.execute(
        "INSERT INTO demo_launches(execution_id,record) VALUES (?1,?2)",
        params![execution, Json::<LaunchRecord>::new(stored)],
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
    let mut statement = db.prepare(&format!(
        "{DEMOS} WHERE ?1 IS NULL OR demos.workspace_id=?1"
    ))?;
    let rows = statement.query_map([workspace], recorded)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The demo a row of [`DEMOS`] holds.
fn recorded(row: &Row<'_>) -> rusqlite::Result<Recorded> {
    let journaled = row
        .get::<_, Json<JournaledRecord>>("journaled")?
        .into_inner();
    let stored = row.get::<_, Json<LaunchRecord>>("launch")?.into_inner();
    Ok(Recorded {
        workspace_id: row.get("workspace_id")?,
        execution_id: row.get("execution_id")?,
        started_at: stored.started_at,
        launch: launch(row.get("name")?, journaled, stored),
        has_run: row.get("has_run")?,
    })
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
