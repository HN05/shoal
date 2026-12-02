//! The store's record of each demo start the daemon drives, by its launch.
use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::demos::{Preset, Scheme, Unplaced};
use shoal_protocol::sessions::Origin;
use shoal_states::states;
use shoal_store::Write;
use shoal_store::records::Json;
use shoal_store::transitions::{Tied, Transition};

use super::decide::Effect;
use super::follow_ups::FollowUps;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a demo start places, as its row keeps it.
    StartRecord(StoredStart) in demo_starts.record;
    schema = crate::SCHEMA;
    samples = tests::starts();
}

states!(
    /// How far a demo start got.
    Step {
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
    /// The place a host opened for its demo, once its worker reported it.
    pub place: Option<Origin>,
}

/// A start's state, with what that state keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    Placing,
    Running,
    Failed(String),
}

shoal_store::lifecycle! {
    /// Where a demo start stands. One that ran or failed stays so.
    pub(crate) StartLifecycle(Step) in demo_starts.state by launch_id: String {
        Placing => Running, Failed;
    }
    schema = crate::SCHEMA;
}

impl State {
    pub(crate) fn step(&self) -> Step {
        match self {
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

/// What a start's row keeps as JSON: when it entered its state, and each
/// part of what it places that no column holds.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredStart {
    changed_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<Origin>,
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
    fn of(start: &Start) -> Self {
        let placed = &start.placed;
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
            changed_at: start.changed_at,
            place: start.place.clone(),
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
            changed_at: _,
            place: _,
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

/// Record `start`, in the state it begins in, which starts `effect`; a
/// start of the same launch recorded before keeps it from being recorded,
/// and from starting anything.
pub(crate) fn begin(tx: &Write<'_>, start: &Start, effect: Effect) -> Result<FollowUps> {
    let added = tx.execute(
        "INSERT INTO demo_starts(launch_id,workspace_id,name,state,error,record)
         VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(launch_id) DO NOTHING",
        params![
            start.launch,
            start.workspace,
            start.name,
            start.state.step(),
            error(&start.state),
            record(start),
        ],
    )?;
    Ok(match added {
        1 => FollowUps::apply(start.clone(), effect),
        _ => FollowUps::default(),
    })
}

/// Move the start of `launch` from `from` to `to` at `now`, which starts
/// `effect`; one another event moved from `from` already stays, and starts
/// nothing.
pub(crate) fn transition(
    tx: &Write<'_>,
    launch: &str,
    from: Step,
    to: &State,
    effect: Option<Effect>,
    now: UnixTime,
) -> Result<FollowUps> {
    let Some(moved) = move_to(tx, launch, from, to, now)? else {
        return Ok(FollowUps::default());
    };
    Ok(match effect {
        Some(effect) => FollowUps::apply(moved, effect),
        None => FollowUps::default(),
    })
}

/// Fail the start of `launch` with `error` at `now`, while it is in `from`.
/// A failure starts nothing.
pub(crate) fn fail(
    tx: &Write<'_>,
    launch: &str,
    from: Step,
    error: String,
    now: UnixTime,
) -> Result<()> {
    move_to(tx, launch, from, &State::Failed(error), now)?;
    Ok(())
}

/// Move the start of `launch` from `from` to `to` at `now`, returning it as
/// moved; none while another event moved it from `from` already.
fn move_to(
    tx: &Write<'_>,
    launch: &str,
    from: Step,
    to: &State,
    now: UnixTime,
) -> Result<Option<Start>> {
    let error = error(to);
    let tied: [Tied<'_>; 1] = [("error", &error)];
    let id = launch.to_owned();
    let moved = StartLifecycle::transition_with(tx, &id, &[from], to.step(), &tied)?;
    if moved != Transition::Moved {
        return Ok(None);
    }
    let Some(start) = find(tx, launch)? else {
        return Ok(None);
    };
    let moved = Start {
        changed_at: now,
        ..start
    };
    tx.execute(
        "UPDATE demo_starts SET record=?2 WHERE launch_id=?1",
        params![launch, record(&moved)],
    )?;
    Ok(Some(moved))
}

/// The error a start in `state` keeps.
fn error(state: &State) -> Option<&str> {
    match state {
        State::Failed(error) => Some(error),
        State::Placing | State::Running => None,
    }
}

fn record(start: &Start) -> Json<StartRecord> {
    Json::new(StoredStart::of(start))
}

/// Record `place` as where the demo of the start of `launch`, while it
/// places it, runs.
pub(crate) fn placed_in(tx: &Write<'_>, launch: &str, place: Origin) -> Result<()> {
    let Some(start) = find(tx, launch)? else {
        return Ok(());
    };
    if start.state != State::Placing {
        return Ok(());
    }
    let placed = Start {
        place: Some(place),
        ..start
    };
    tx.execute(
        "UPDATE demo_starts SET record=?2 WHERE launch_id=?1",
        params![launch, record(&placed)],
    )?;
    Ok(())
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
    let mut statement = db.prepare(&format!("{SELECT} WHERE state=?1"))?;
    let starts = statement.query_map([Step::Placing], start)?;
    Ok(starts.collect::<rusqlite::Result<_>>()?)
}

/// The start that claims the demo `name` of `workspace`.
pub(crate) fn claim(db: &Connection, workspace: &SpaceId, name: &str) -> Result<Option<Start>> {
    let start = db
        .query_row(
            &format!("{SELECT} WHERE workspace_id=?1 AND name=?2 AND state=?3"),
            params![workspace, name, Step::Placing],
            start,
        )
        .optional()?;
    Ok(start)
}

/// Forget the starts that ran or failed before `before`.
pub(crate) fn forget_ended(tx: &Write<'_>, before: UnixTime) -> Result<()> {
    let ended: Vec<Start> = {
        let mut statement = tx.prepare(&format!("{SELECT} WHERE state IN (?1,?2)"))?;
        let starts = statement.query_map(params![Step::Running, Step::Failed], start)?;
        starts.collect::<rusqlite::Result<_>>()?
    };
    for start in ended.iter().filter(|start| start.changed_at < before) {
        tx.execute(
            "DELETE FROM demo_starts WHERE launch_id=?1",
            [&start.launch],
        )?;
    }
    Ok(())
}

const SELECT: &str = "SELECT launch_id,workspace_id,name,state,error,record FROM demo_starts";

fn start(row: &Row<'_>) -> rusqlite::Result<Start> {
    let launch: String = row.get("launch_id")?;
    let name: String = row.get("name")?;
    let state = match row.get::<_, Step>("state")? {
        Step::Placing => State::Placing,
        Step::Running => State::Running,
        Step::Failed => State::Failed(row.get("error")?),
    };
    let stored = row.get::<_, Json<StartRecord>>("record")?.into_inner();
    Ok(Start {
        changed_at: stored.changed_at,
        place: stored.place.clone(),
        placed: stored.placed(launch.clone(), name.clone()),
        launch,
        workspace: row.get("workspace_id")?,
        name,
        state,
    })
}

#[cfg(test)]
mod tests;
