//! The `claims` table and its subjects: taking a claim when nothing
//! conflicting holds its subjects, and releasing it.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_store::Write;

use super::{ClaimId, ClaimKind, ClaimMode, DaemonRun, Wanted};
use crate::signals::{Wake, Wakes};

/// Record `wanted` for `run`, unless a claim that conflicts with it holds
/// one of its subjects.
pub fn take(tx: &Write, run: &DaemonRun, wanted: &Wanted) -> Result<Option<ClaimId>> {
    if conflicts(tx, wanted)? {
        return Ok(None);
    }
    tx.execute(
        "INSERT INTO claims (kind, mode, daemon_run) VALUES (?1, ?2, ?3)",
        params![wanted.kind, wanted.mode, run.as_str()],
    )?;
    let id = tx.last_insert_rowid();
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
    tx.execute("DELETE FROM claims WHERE daemon_run != ?1", [run.as_str()])?;
    Ok(Wake::Claims.into())
}

/// Whether a claim of `kind` holds `subject`.
pub fn held(db: &Connection, kind: ClaimKind, subject: &str) -> Result<bool> {
    let held = db
        .query_row(
            "SELECT 1 FROM claim_subjects s JOIN claims c ON c.id = s.claim
             WHERE s.subject = ?1 AND c.kind = ?2",
            params![subject, kind],
            |_| Ok(()),
        )
        .optional()?;
    Ok(held.is_some())
}

/// Whether an exclusive claim of `kind` holds `subject`.
pub fn held_exclusively(db: &Connection, kind: ClaimKind, subject: &str) -> Result<bool> {
    let modes = held_modes(db, kind, &[subject.to_owned()])?;
    Ok(modes.contains(&ClaimMode::Exclusive))
}

/// The modes of the claims of `kind` that hold any of `subjects`.
fn held_modes(db: &Connection, kind: ClaimKind, subjects: &[String]) -> Result<Vec<ClaimMode>> {
    let mut query = db.prepare_cached(
        "SELECT c.mode FROM claim_subjects s JOIN claims c ON c.id = s.claim
         WHERE s.subject = ?1 AND c.kind = ?2",
    )?;
    let mut modes = Vec::new();
    for subject in subjects {
        let rows = query.query_map(params![subject, kind], |row| row.get(0))?;
        for mode in rows {
            modes.push(mode?);
        }
    }
    Ok(modes)
}
