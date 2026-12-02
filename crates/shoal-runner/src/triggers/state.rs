//! Each trigger's runtime state in the store.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::launches::Launch;
use shoal_protocol::triggers::{RunOutcome, TriggerRun};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a trigger's queued run launches, as its row keeps it.
    pub WaitingRecord(Waiting) in trigger_runs.launch;
    schema = crate::SCHEMA;
    samples = tests::waiting();
}

/// How many runs a trigger's history keeps, besides its queued run and
/// its last started one, which overlap reads.
pub const HISTORY: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct State {
    pub paused: bool,
    /// When Shoal first read the trigger.
    pub created_at: UnixTime,
    /// Its source counts the times it would fire after this.
    pub counted_from: UnixTime,
    /// The last firing that reached a run.
    pub last_fired_at: Option<UnixTime>,
}

impl State {
    /// The last firing, or before the first, when Shoal first read the
    /// trigger, which a firing's input names as the time before it.
    pub fn previous(&self) -> UnixTime {
        self.last_fired_at.unwrap_or(self.created_at)
    }
}

/// What a queued run launches once the agent of the trigger's last space
/// stops: its launch, and the key it keeps once started.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Waiting {
    pub launch: Launch,
    pub key: Option<String>,
}

/// What a started run launched: the space it started, or the agent queue
/// entry of a new space's launch that waits there to open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Started {
    Space(SpaceId),
    Entry(QueueEntryId),
}

impl Started {
    /// What a run that launched `space`, else `entry`, launched.
    fn of(space: Option<SpaceId>, entry: Option<QueueEntryId>) -> Option<Self> {
        space.map(Self::Space).or(entry.map(Self::Entry))
    }

    pub fn columns(&self) -> (Option<&SpaceId>, Option<&QueueEntryId>) {
        match self {
            Self::Space(space) => (Some(space), None),
            Self::Entry(entry) => (None, Some(entry)),
        }
    }
}

impl std::fmt::Display for Started {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Space(space) => write!(f, "space {space}"),
            Self::Entry(entry) => write!(f, "queued launch {entry}"),
        }
    }
}

pub struct Queued {
    pub id: i64,
    /// What it waits for: the trigger's last launch, until its agent stops.
    pub waits_for: Started,
    pub waiting: Waiting,
}

/// The state of the trigger `name` of `scope`, recorded as new and active
/// at `now` the first time it is read.
pub fn state(db: &Write<'_>, scope: &str, name: &str, now: UnixTime) -> Result<State> {
    db.execute(
        "INSERT OR IGNORE INTO trigger_states(scope,name,created_at,counted_from)
            VALUES (?1,?2,?3,?3)",
        params![scope, name, now],
    )?;
    Ok(db.query_row(
        "SELECT paused,created_at,counted_from,last_fired_at FROM trigger_states
            WHERE scope=?1 AND name=?2",
        params![scope, name],
        |row| {
            Ok(State {
                paused: row.get(0)?,
                created_at: row.get(1)?,
                counted_from: row.get(2)?,
                last_fired_at: row.get(3)?,
            })
        },
    )?)
}

/// Pause the trigger, or resume it counting from `now`, so a resume never
/// catches up: its issues' delays start again too.
pub fn set_paused(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    paused: bool,
    now: UnixTime,
) -> Result<()> {
    state(db, scope, name, now)?;
    let changed = db.execute(
        "UPDATE trigger_states SET paused=?3,
            counted_from=CASE WHEN ?3 THEN counted_from ELSE ?4 END
            WHERE scope=?1 AND name=?2 AND paused<>?3",
        params![scope, name, paused, now],
    )?;
    if changed > 0 && !paused {
        db.execute(
            "DELETE FROM trigger_issues WHERE scope=?1 AND name=?2",
            params![scope, name],
        )?;
    }
    Ok(())
}

/// Have the trigger's source count from `to`.
pub fn count_from(db: &Write<'_>, scope: &str, name: &str, to: UnixTime) -> Result<()> {
    db.execute(
        "UPDATE trigger_states SET counted_from=?3 WHERE scope=?1 AND name=?2",
        params![scope, name, to],
    )?;
    Ok(())
}

pub fn fired(db: &Write<'_>, scope: &str, name: &str, at: UnixTime) -> Result<()> {
    db.execute(
        "UPDATE trigger_states SET last_fired_at=?3 WHERE scope=?1 AND name=?2",
        params![scope, name, at],
    )?;
    Ok(())
}

/// Add `run` to the trigger's history, with what a queued run waits to
/// launch. Drop the oldest runs beyond [`HISTORY`], but keep the queued
/// run and the last started one.
pub fn record(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    run: &TriggerRun,
    waiting: Option<&Waiting>,
) -> Result<()> {
    let waiting = waiting.map(|waiting| Json::<WaitingRecord>::new(waiting.clone()));
    db.execute(
        "INSERT INTO trigger_runs(scope,name,at,origin,outcome,reason,space_id,queue_entry,launch,
                issue)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            scope,
            name,
            run.at,
            run.origin,
            run.outcome,
            run.reason,
            run.space_id,
            run.queue_entry,
            waiting,
            run.issue,
        ],
    )?;
    db.execute(
        "DELETE FROM trigger_runs WHERE scope=?1 AND name=?2 AND outcome<>?4
            AND id NOT IN (
                SELECT id FROM trigger_runs WHERE scope=?1 AND name=?2 ORDER BY id DESC LIMIT ?3)
            AND id NOT IN (
                SELECT id FROM trigger_runs WHERE scope=?1 AND name=?2 AND outcome=?5
                    AND (space_id IS NOT NULL OR queue_entry IS NOT NULL)
                ORDER BY id DESC LIMIT 1)",
        params![
            scope,
            name,
            HISTORY,
            RunOutcome::Queued,
            RunOutcome::Started
        ],
    )?;
    Ok(())
}

pub fn last_run(db: &Connection, scope: &str, name: &str) -> Result<Option<TriggerRun>> {
    Ok(db
        .query_row(
            "SELECT at,origin,outcome,reason,space_id,queue_entry,issue FROM trigger_runs
                WHERE scope=?1 AND name=?2 ORDER BY id DESC LIMIT 1",
            params![scope, name],
            |row| {
                Ok(TriggerRun {
                    at: row.get(0)?,
                    origin: row.get(1)?,
                    outcome: row.get(2)?,
                    reason: row.get(3)?,
                    space_id: row.get(4)?,
                    queue_entry: row.get(5)?,
                    issue: row.get(6)?,
                })
            },
        )
        .optional()?)
}

/// The trigger's newest started run that launched something, by its ID,
/// with what it launched.
pub fn last_started(db: &Connection, scope: &str, name: &str) -> Result<Option<(i64, Started)>> {
    let row = db
        .query_row(
            "SELECT id,space_id,queue_entry FROM trigger_runs
                WHERE scope=?1 AND name=?2 AND outcome=?3
                    AND (space_id IS NOT NULL OR queue_entry IS NOT NULL)
                ORDER BY id DESC LIMIT 1",
            params![scope, name, RunOutcome::Started],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(row.and_then(|(id, space, entry)| Some((id, Started::of(space, entry)?))))
}

/// Record that the run `id`, whose launch waited in the agent queue,
/// opened `space`.
pub fn opened(db: &Write<'_>, id: i64, space: &SpaceId) -> Result<()> {
    db.execute(
        "UPDATE trigger_runs SET space_id=?2 WHERE id=?1",
        params![id, space],
    )?;
    Ok(())
}

pub fn queued(db: &Connection, scope: &str, name: &str) -> Result<Option<Queued>> {
    let row = db
        .query_row(
            "SELECT id,space_id,queue_entry,launch FROM trigger_runs
                WHERE scope=?1 AND name=?2 AND outcome=?3 ORDER BY id LIMIT 1",
            params![scope, name, RunOutcome::Queued],
            |row| {
                let started = Started::of(row.get(1)?, row.get(2)?);
                Ok((row.get(0)?, started, row.get::<_, Json<WaitingRecord>>(3)?))
            },
        )
        .optional()?;
    let Some((id, Some(waits_for), waiting)) = row else {
        return Ok(None);
    };
    Ok(Some(Queued {
        id,
        waits_for,
        waiting: waiting.into_inner(),
    }))
}

/// Record how the queued run `id` ended, as `run` did: started, with what
/// it launched, or failed for its reason.
pub fn settle(db: &Write<'_>, id: i64, run: &TriggerRun) -> Result<()> {
    db.execute(
        "UPDATE trigger_runs SET outcome=?2,reason=?3,space_id=?4,queue_entry=?5,launch=NULL
            WHERE id=?1",
        params![id, run.outcome, run.reason, run.space_id, run.queue_entry],
    )?;
    Ok(())
}

/// Whether a run the trigger started within its window had `key`; keys
/// whose window ended are forgotten.
pub fn key_is_live(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    key: &str,
    now: UnixTime,
) -> Result<bool> {
    db.execute(
        "DELETE FROM trigger_keys WHERE expires_at<=?1",
        params![now],
    )?;
    Ok(db
        .query_row(
            "SELECT 1 FROM trigger_keys WHERE scope=?1 AND name=?2 AND key=?3",
            params![scope, name, key],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Keep `key` of a run the trigger started until `expires_at`.
pub fn keep_key(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    key: &str,
    expires_at: UnixTime,
) -> Result<()> {
    db.execute(
        "INSERT INTO trigger_keys(scope,name,key,expires_at) VALUES (?1,?2,?3,?4)
            ON CONFLICT(scope,name,key) DO UPDATE SET expires_at=excluded.expires_at",
        params![scope, name, key, expires_at],
    )?;
    Ok(())
}

/// Forget the runtime state of the triggers of the repository `id`, which
/// goes.
pub fn forget_repository(db: &Write<'_>, id: &RepositoryId) -> Result<()> {
    db.execute("DELETE FROM trigger_states WHERE scope=?1", [id])?;
    db.execute("DELETE FROM trigger_runs WHERE scope=?1", [id])?;
    db.execute("DELETE FROM trigger_keys WHERE scope=?1", [id])?;
    db.execute("DELETE FROM trigger_issues WHERE scope=?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests;
