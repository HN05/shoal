//! The `claims` table, the state beside each claim and its subjects:
//! taking a claim when nothing conflicting holds its subjects, and
//! releasing it.
use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::Write;
use shoal_store::records::Json;

use super::{ClaimId, ClaimKind, ClaimMode, DaemonRun, Wanted};
use crate::signals::{Wake, Wakes};

shoal_store::stored_record! {
    /// What a claim orders and the daemon run that recorded it, beside its
    /// mode.
    StateRecord(StoredState) in claim_states.record;
    schema = crate::SCHEMA;
    samples = tests::states();
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct StoredState {
    kind: ClaimKind,
    daemon_run: String,
}

/// Record `wanted` for `run`, unless a claim that conflicts with it holds
/// one of its subjects.
pub fn take(tx: &Write, run: &DaemonRun, wanted: &Wanted) -> Result<Option<ClaimId>> {
    if conflicts(tx, wanted)? {
        return Ok(None);
    }
    tx.execute("INSERT INTO claims DEFAULT VALUES", [])?;
    let id = tx.last_insert_rowid();
    let state = Json::<StateRecord>::new(StoredState {
        kind: wanted.kind,
        daemon_run: run.as_str().to_owned(),
    });
    tx.execute(
        "INSERT INTO claim_states (id, mode, record) VALUES (?1, ?2, ?3)",
        params![id, wanted.mode, state],
    )?;
    let mut subject = tx.prepare("INSERT INTO claim_subjects (claim, subject) VALUES (?1, ?2)")?;
    for name in &wanted.subjects {
        subject.execute(params![id, name])?;
    }
    Ok(Some(ClaimId(id)))
}

/// Whether a claim that conflicts with `wanted` holds any of its subjects.
pub fn conflicts(db: &Connection, wanted: &Wanted) -> Result<bool> {
    let held = held_modes(db, wanted.kind, &wanted.subjects)?;
    Ok(held
        .into_iter()
        .any(|mode| wanted.mode.conflicts_with(mode)))
}

/// Release the claim `id`, waking the waits for it. A claim already
/// released stays so.
pub fn release(tx: &Write, ClaimId(id): ClaimId) -> Result<Wakes> {
    tx.execute("DELETE FROM claims WHERE id = ?1", [id])?;
    Ok(Wake::Claims.into())
}

/// Release every claim another daemon run than `run` recorded.
pub fn release_other_runs(tx: &Write, run: &DaemonRun) -> Result<Wakes> {
    let mut release = tx.prepare("DELETE FROM claims WHERE id = ?1")?;
    for (id, state) in states(tx)? {
        if state.daemon_run != run.as_str() {
            release.execute([id])?;
        }
    }
    Ok(Wake::Claims.into())
}

/// The subjects the claim `id` holds.
pub fn subjects(db: &Connection, ClaimId(id): ClaimId) -> Result<Vec<String>> {
    let mut query = db.prepare_cached("SELECT subject FROM claim_subjects WHERE claim = ?1")?;
    let subjects = query.query_map([id], |row| row.get(0))?;
    Ok(subjects.collect::<rusqlite::Result<_>>()?)
}

/// Every recorded claim's state, by its ID.
fn states(db: &Connection) -> Result<Vec<(i64, StoredState)>> {
    let mut statement = db.prepare("SELECT id, record FROM claim_states")?;
    let states = statement.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get::<_, Json<StateRecord>>(1)?.into_inner(),
        ))
    })?;
    Ok(states.collect::<rusqlite::Result<_>>()?)
}

/// Whether a claim of `kind` holds `subject`.
pub fn held(db: &Connection, kind: ClaimKind, subject: &str) -> Result<bool> {
    Ok(!held_modes(db, kind, &[subject.to_owned()])?.is_empty())
}

/// Whether an exclusive claim of `kind` holds `subject`.
pub fn held_exclusively(db: &Connection, kind: ClaimKind, subject: &str) -> Result<bool> {
    let modes = held_modes(db, kind, &[subject.to_owned()])?;
    Ok(modes.contains(&ClaimMode::Exclusive))
}

/// The claim of `kind` that holds `subject`, if one does: the first,
/// since a shared one may share it.
pub fn holder(db: &Connection, kind: ClaimKind, subject: &str) -> Result<Option<ClaimId>> {
    let mut query = db.prepare_cached(
        "SELECT c.id, c.record FROM claim_subjects s JOIN claim_states c ON c.id = s.claim
         WHERE s.subject = ?1 ORDER BY c.id",
    )?;
    let rows = query.query_map([subject], |row| {
        Ok((
            row.get(0)?,
            row.get::<_, Json<StateRecord>>(1)?.into_inner(),
        ))
    })?;
    for row in rows {
        let (id, state): (i64, StoredState) = row?;
        if state.kind == kind {
            return Ok(Some(ClaimId(id)));
        }
    }
    Ok(None)
}

/// The modes of the claims of `kind` that hold any of `subjects`.
fn held_modes(db: &Connection, kind: ClaimKind, subjects: &[String]) -> Result<Vec<ClaimMode>> {
    let mut query = db.prepare_cached(
        "SELECT c.mode, c.record FROM claim_subjects s JOIN claim_states c ON c.id = s.claim
         WHERE s.subject = ?1",
    )?;
    let mut modes = Vec::new();
    for subject in subjects {
        let rows = query.query_map([subject], |row| {
            Ok((
                row.get(0)?,
                row.get::<_, Json<StateRecord>>(1)?.into_inner(),
            ))
        })?;
        for row in rows {
            let (mode, state): (ClaimMode, StoredState) = row?;
            if state.kind == kind {
                modes.push(mode);
            }
        }
    }
    Ok(modes)
}

#[cfg(test)]
mod tests;
