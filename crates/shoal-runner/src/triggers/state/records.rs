//! The rows of the triggers' runtime state: each trigger's state, its runs,
//! the keys of the runs it started and the spaces it started for subjects.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::triggers::{RunOutcome, TriggerRun};
use shoal_store::Write;
use shoal_store::records::Json;

use super::{State, Waiting};
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a trigger's queued run launches, as its row keeps it.
    pub WaitingRecord(Waiting) in trigger_runs.launch;
    schema = crate::SCHEMA;
    samples = tests::waiting();
}

shoal_store::stored_record! {
    /// A trigger's state beside its scope, its name and whether it is
    /// paused.
    StateRecord(StoredState) in trigger_states.record;
    schema = crate::SCHEMA;
    samples = tests::states();
}

shoal_store::stored_record! {
    /// A run of a trigger beside its trigger, its origin and its outcome.
    RunRecord(StoredRun) in trigger_runs.record;
    schema = crate::SCHEMA;
    samples = tests::runs();
}

shoal_store::stored_record! {
    /// How long a trigger keeps the key of a run it started.
    KeyRecord(StoredKey) in trigger_keys.record;
    schema = crate::SCHEMA;
    samples = tests::keys();
}

shoal_store::stored_record! {
    /// The space a continuing trigger last started for a subject.
    SubjectRecord(StoredSubject) in trigger_subjects.record;
    schema = crate::SCHEMA;
    samples = tests::subjects();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredState {
    created_at: UnixTime,
    counted_from: UnixTime,
    last_fired_at: Option<UnixTime>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct StoredRun {
    at: UnixTime,
    reason: Option<String>,
    space_id: Option<SpaceId>,
    queue_entry: Option<QueueEntryId>,
    issue: Option<ItemRef>,
}

impl StoredRun {
    fn of(run: &TriggerRun) -> Self {
        Self {
            at: run.at,
            reason: run.reason.clone(),
            space_id: run.space_id.clone(),
            queue_entry: run.queue_entry.clone(),
            issue: run.issue.clone(),
        }
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredKey {
    expires_at: UnixTime,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredSubject {
    space_id: SpaceId,
}

/// The key of a run a trigger started, kept until `expires_at`.
pub struct KeptKey {
    pub scope: String,
    pub name: String,
    pub key: String,
    pub expires_at: UnixTime,
}

pub fn state(db: &Connection, scope: &str, name: &str) -> Result<Option<State>> {
    Ok(db
        .query_row(
            "SELECT paused,record FROM trigger_states WHERE scope=?1 AND name=?2",
            params![scope, name],
            |row| {
                let stored = row.get::<_, Json<StateRecord>>(1)?.into_inner();
                Ok(State {
                    paused: row.get(0)?,
                    created_at: stored.created_at,
                    counted_from: stored.counted_from,
                    last_fired_at: stored.last_fired_at,
                })
            },
        )
        .optional()?)
}

pub fn keep_state(db: &Write<'_>, scope: &str, name: &str, state: &State) -> Result<()> {
    let record = Json::<StateRecord>::new(StoredState {
        created_at: state.created_at,
        counted_from: state.counted_from,
        last_fired_at: state.last_fired_at,
    });
    db.execute(
        "INSERT INTO trigger_states(scope,name,paused,record) VALUES (?1,?2,?3,?4)
            ON CONFLICT(scope,name) DO UPDATE SET paused=excluded.paused,record=excluded.record",
        params![scope, name, state.paused, record],
    )?;
    Ok(())
}

pub fn add_run(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    run: &TriggerRun,
    waiting: Option<&Waiting>,
) -> Result<()> {
    let waiting = waiting.map(|waiting| Json::<WaitingRecord>::new(waiting.clone()));
    let record = Json::<RunRecord>::new(StoredRun::of(run));
    db.execute(
        "INSERT INTO trigger_runs(scope,name,origin,outcome,launch,record)
            VALUES (?1,?2,?3,?4,?5,?6)",
        params![scope, name, run.origin, run.outcome, waiting, record],
    )?;
    Ok(())
}

const RUN_COLUMNS: &str = "id,origin,outcome,record";

/// A run's ID and the run, from a row of [`RUN_COLUMNS`].
fn run(row: &Row<'_>) -> rusqlite::Result<(i64, TriggerRun)> {
    let stored = row.get::<_, Json<RunRecord>>(3)?.into_inner();
    let run = TriggerRun {
        at: stored.at,
        origin: row.get(1)?,
        outcome: row.get(2)?,
        reason: stored.reason,
        space_id: stored.space_id,
        queue_entry: stored.queue_entry,
        issue: stored.issue,
    };
    Ok((row.get(0)?, run))
}

/// The trigger's runs by their IDs, newest first.
pub fn runs(db: &Connection, scope: &str, name: &str) -> Result<Vec<(i64, TriggerRun)>> {
    Ok(db
        .prepare(&format!(
            "SELECT {RUN_COLUMNS} FROM trigger_runs WHERE scope=?1 AND name=?2 ORDER BY id DESC"
        ))?
        .query_map(params![scope, name], run)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn last_run(db: &Connection, scope: &str, name: &str) -> Result<Option<(i64, TriggerRun)>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {RUN_COLUMNS} FROM trigger_runs WHERE scope=?1 AND name=?2
                    ORDER BY id DESC LIMIT 1"
            ),
            params![scope, name],
            run,
        )
        .optional()?)
}

/// The trigger's oldest queued run, with what it waits to launch.
pub fn first_queued(
    db: &Connection,
    scope: &str,
    name: &str,
) -> Result<Option<(i64, TriggerRun, Waiting)>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {RUN_COLUMNS},launch FROM trigger_runs
                    WHERE scope=?1 AND name=?2 AND outcome=?3 ORDER BY id LIMIT 1"
            ),
            params![scope, name, RunOutcome::Queued],
            |row| {
                let (id, queued) = run(row)?;
                let waiting = row.get::<_, Json<WaitingRecord>>(4)?.into_inner();
                Ok((id, queued, waiting))
            },
        )
        .optional()?)
}

/// Change the run `id` with `change`, when it is still kept.
pub fn amend_run(db: &Write<'_>, id: i64, change: impl FnOnce(&mut TriggerRun)) -> Result<()> {
    let Some((_, mut run)) = (db.query_row(
        &format!("SELECT {RUN_COLUMNS} FROM trigger_runs WHERE id=?1"),
        [id],
        run,
    ))
    .optional()?
    else {
        return Ok(());
    };
    change(&mut run);
    let record = Json::<RunRecord>::new(StoredRun::of(&run));
    db.execute(
        "UPDATE trigger_runs SET record=?2 WHERE id=?1",
        params![id, record],
    )?;
    Ok(())
}

/// Record how the queued run `id` ended, as `settled` did, keeping its
/// time, origin and issue, and dropping what it waited to launch.
pub fn settle_run(db: &Write<'_>, id: i64, settled: &TriggerRun) -> Result<()> {
    amend_run(db, id, |run| {
        run.reason = settled.reason.clone();
        run.space_id = settled.space_id.clone();
        run.queue_entry = settled.queue_entry.clone();
    })?;
    db.execute(
        "UPDATE trigger_runs SET outcome=?2,launch=NULL WHERE id=?1",
        params![id, settled.outcome],
    )?;
    Ok(())
}

pub fn forget_run(db: &Write<'_>, id: i64) -> Result<()> {
    db.execute("DELETE FROM trigger_runs WHERE id=?1", [id])?;
    Ok(())
}

/// The keys every trigger keeps.
pub fn keys(db: &Connection) -> Result<Vec<KeptKey>> {
    Ok(db
        .prepare("SELECT scope,name,key,record FROM trigger_keys")?
        .query_map([], |row| {
            Ok(KeptKey {
                scope: row.get(0)?,
                name: row.get(1)?,
                key: row.get(2)?,
                expires_at: row.get::<_, Json<KeyRecord>>(3)?.into_inner().expires_at,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn keep_key(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    key: &str,
    expires_at: UnixTime,
) -> Result<()> {
    let record = Json::<KeyRecord>::new(StoredKey { expires_at });
    db.execute(
        "INSERT INTO trigger_keys(scope,name,key,record) VALUES (?1,?2,?3,?4)
            ON CONFLICT(scope,name,key) DO UPDATE SET record=excluded.record",
        params![scope, name, key, record],
    )?;
    Ok(())
}

pub fn forget_key(db: &Write<'_>, kept: &KeptKey) -> Result<()> {
    db.execute(
        "DELETE FROM trigger_keys WHERE scope=?1 AND name=?2 AND key=?3",
        params![kept.scope, kept.name, kept.key],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;

/// The space the trigger last started for each subject, by the subject's
/// key.
pub fn subjects(db: &Connection, scope: &str, name: &str) -> Result<Vec<(String, SpaceId)>> {
    Ok(db
        .prepare("SELECT subject,record FROM trigger_subjects WHERE scope=?1 AND name=?2")?
        .query_map(params![scope, name], |row| {
            let stored = row.get::<_, Json<SubjectRecord>>(1)?.into_inner();
            Ok((row.get(0)?, stored.space_id))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn keep_subject(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    subject: &str,
    space: &SpaceId,
) -> Result<()> {
    let record = Json::<SubjectRecord>::new(StoredSubject {
        space_id: space.clone(),
    });
    db.execute(
        "INSERT INTO trigger_subjects(scope,name,subject,record) VALUES (?1,?2,?3,?4)
            ON CONFLICT(scope,name,subject) DO UPDATE SET record=excluded.record",
        params![scope, name, subject, record],
    )?;
    Ok(())
}

pub fn forget_subject(db: &Write<'_>, scope: &str, name: &str, subject: &str) -> Result<()> {
    db.execute(
        "DELETE FROM trigger_subjects WHERE scope=?1 AND name=?2 AND subject=?3",
        params![scope, name, subject],
    )?;
    Ok(())
}
