//! The store's record of each demo start the daemon drives, by its launch.
use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Preset, Scheme, Unplaced};
use shoal_states::states;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::transitions::{Tied, Transition};

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a demo start places, as its row keeps it.
    StartRecord(StoredStart) in demo_starts.record;
    samples = tests::starts();
}

states!(
    /// How far a demo start got.
    Step {
        /// It waits for the demo it replaces to end.
        Replacing => "replacing",
        /// Its worker places its demo, or placed it and its wrapper has yet
        /// to run the command.
        Placing => "placing",
        /// Its demo ran its command.
        Running => "running",
        /// It failed, as its error says.
        Failed => "failed",
    }
);

/// A demo start as its row keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Start {
    pub launch: String,
    pub workspace: SpaceId,
    pub name: String,
    pub state: State,
    /// When it entered its state.
    pub changed_at: UnixTime,
    pub placed: Placed,
}

/// A start's state, with what that state keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    /// It waits for this execution's demo to end.
    Replacing(ExecutionId),
    Placing,
    Running,
    Failed(String),
}

shoal_store::lifecycle! {
    /// Where a demo start stands. One that ran or failed stays so.
    pub(crate) StartLifecycle(Step) in demo_starts.state by launch_id: String {
        Replacing => Placing, Failed;
        Placing => Running, Failed;
    }
}

impl State {
    pub(crate) fn step(&self) -> Step {
        match self {
            Self::Replacing(_) => Step::Replacing,
            Self::Placing => Step::Placing,
            Self::Running => Step::Running,
            Self::Failed(_) => Step::Failed,
        }
    }
}

/// What a start places: its demo, the command it runs, the variables of the
/// terminal whose host opens its place, and the space whose coordinator
/// hears that it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placed {
    pub demo: Unplaced,
    pub command: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub tells: Option<SpaceId>,
}

/// What a start's row keeps as JSON of what it places: each part no column
/// holds.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredStart {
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
    command: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tells: Option<SpaceId>,
}

impl StoredStart {
    fn of(placed: &Placed) -> Self {
        let Unplaced {
            id: _,
            name: _,
            preset,
            open,
            scheme,
            viewer_command,
            environment,
        } = placed.demo.clone();
        Self {
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            command: placed.command.clone(),
            env: placed.env.clone(),
            tells: placed.tells.clone(),
        }
    }

    /// What the start of `launch`, of the demo `name`, places.
    fn placed(self, launch: String, name: String) -> Placed {
        let Self {
            preset,
            open,
            scheme,
            viewer_command,
            environment,
            command,
            env,
            tells,
        } = self;
        Placed {
            demo: Unplaced {
                id: launch,
                name,
                preset,
                open,
                scheme,
                viewer_command,
                environment,
            },
            command,
            env,
            tells,
        }
    }
}

/// Record `start`, in the state it begins in; whether it was recorded,
/// which a start of the same launch recorded before keeps it from.
pub(crate) fn begin(tx: &Write<'_>, start: &Start) -> Result<bool> {
    let (replaces, error) = columns(&start.state);
    let added = tx.execute(
        "INSERT INTO demo_starts(launch_id,workspace_id,name,state,replaces,error,changed_at,record)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(launch_id) DO NOTHING",
        params![
            start.launch,
            start.workspace,
            start.name,
            start.state.step(),
            replaces,
            error,
            start.changed_at,
            Json::<StartRecord>::new(StoredStart::of(&start.placed)),
        ],
    )?;
    Ok(added == 1)
}

/// Move the start of `launch` from `from` to `to` at `now`; whether it was
/// still in `from`, which another event may have moved it from.
pub(crate) fn transition(
    tx: &Write<'_>,
    launch: &str,
    from: Step,
    to: &State,
    now: UnixTime,
) -> Result<bool> {
    let (replaces, error) = columns(to);
    let tied: [Tied<'_>; 2] = [("replaces", &replaces), ("error", &error)];
    let id = launch.to_owned();
    let moved = StartLifecycle::transition_with(tx, &id, &[from], to.step(), &tied)?;
    if moved != Transition::Moved {
        return Ok(false);
    }
    tx.execute(
        "UPDATE demo_starts SET changed_at=?2 WHERE launch_id=?1",
        params![launch, now],
    )?;
    Ok(true)
}

fn columns(state: &State) -> (Option<&ExecutionId>, Option<&str>) {
    match state {
        State::Replacing(execution) => (Some(execution), None),
        State::Failed(error) => (None, Some(error.as_str())),
        State::Placing | State::Running => (None, None),
    }
}

/// The start of `launch`.
pub(crate) fn find(db: &Connection, launch: &str) -> Result<Option<Start>> {
    let start = db
        .query_row(&format!("{SELECT} WHERE launch_id=?1"), [launch], start)
        .optional()?;
    Ok(start)
}

/// The starts that claim their demo's name, which the driver moves on.
pub(crate) fn claiming(db: &Connection) -> Result<Vec<Start>> {
    let mut statement = db.prepare(&format!(
        "{SELECT} WHERE state IN (?1,?2) ORDER BY changed_at"
    ))?;
    let starts = statement.query_map(params![Step::Replacing, Step::Placing], start)?;
    Ok(starts.collect::<rusqlite::Result<_>>()?)
}

/// The start that claims the demo `name` of `workspace`.
pub(crate) fn claim(db: &Connection, workspace: &SpaceId, name: &str) -> Result<Option<Start>> {
    let start = db
        .query_row(
            &format!("{SELECT} WHERE workspace_id=?1 AND name=?2 AND state IN (?3,?4)"),
            params![workspace, name, Step::Replacing, Step::Placing],
            start,
        )
        .optional()?;
    Ok(start)
}

/// Forget the starts that ran or failed before `before`.
pub(crate) fn forget_ended(tx: &Write<'_>, before: UnixTime) -> Result<()> {
    tx.execute(
        "DELETE FROM demo_starts WHERE state IN (?1,?2) AND changed_at<?3",
        params![Step::Running, Step::Failed, before],
    )?;
    Ok(())
}

const SELECT: &str =
    "SELECT launch_id,workspace_id,name,state,replaces,error,changed_at,record FROM demo_starts";

fn start(row: &Row<'_>) -> rusqlite::Result<Start> {
    let launch: String = row.get("launch_id")?;
    let name: String = row.get("name")?;
    let state = match row.get::<_, Step>("state")? {
        Step::Replacing => State::Replacing(row.get("replaces")?),
        Step::Placing => State::Placing,
        Step::Running => State::Running,
        Step::Failed => State::Failed(row.get("error")?),
    };
    let stored: Json<StartRecord> = row.get("record")?;
    Ok(Start {
        placed: stored.into_inner().placed(launch.clone(), name.clone()),
        launch,
        workspace: row.get("workspace_id")?,
        name,
        state,
        changed_at: row.get("changed_at")?,
    })
}

#[cfg(test)]
mod tests;
