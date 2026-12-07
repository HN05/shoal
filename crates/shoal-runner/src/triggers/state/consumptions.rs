//! The PRs whose label request a consuming `pull_request` trigger took:
//! from the firing that takes it, before its launch, until a pass sees the
//! label gone.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::triggers::{RunOutcome, TriggerRun};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// When the trigger took a PR's label request, beside the trigger and
    /// the PR's URL.
    TakenRecord(StoredTaken) in trigger_consumptions.record;
    schema = crate::SCHEMA;
    samples = tests::taken();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredTaken {
    taken_at: UnixTime,
}

/// Whether a run with `outcome` took the PR's request, so its label can go:
/// it started, continued or queued, or found that one had. A run that
/// failed or was skipped leaves the label, and the next pass fires again.
pub fn took_request(outcome: RunOutcome) -> bool {
    match outcome {
        RunOutcome::Started
        | RunOutcome::Continued
        | RunOutcome::Queued
        | RunOutcome::Duplicate => true,
        RunOutcome::Skipped | RunOutcome::Failed => false,
    }
}

/// Take the request of the PR `url` for the trigger `name` of `scope` at
/// `at`, in the transaction that records the firing, before its launch: a
/// crash then leaves the label for the next pass to remove, so the request
/// launches at most once.
pub fn take(db: &Write<'_>, scope: &str, name: &str, url: &ItemRef, at: UnixTime) -> Result<()> {
    let record = Json::<TakenRecord>::new(StoredTaken { taken_at: at });
    db.execute(
        "INSERT INTO trigger_consumptions(scope,name,url,record) VALUES (?1,?2,?3,?4)
            ON CONFLICT(scope,name,url) DO UPDATE SET record=excluded.record",
        params![scope, name, url, record],
    )?;
    Ok(())
}

/// Give back the request `run` was for, in the transaction that records
/// the run, unless the run took it: the next pass then fires again.
pub fn settle_run(db: &Write<'_>, scope: &str, name: &str, run: &TriggerRun) -> Result<()> {
    match &run.item {
        Some(url) if !took_request(run.outcome) => forget(db, scope, name, url),
        _ => Ok(()),
    }
}

/// The PRs whose request the trigger `name` of `scope` took.
pub fn taken(db: &Connection, scope: &str, name: &str) -> Result<HashSet<ItemRef>> {
    Ok(db
        .prepare("SELECT url FROM trigger_consumptions WHERE scope=?1 AND name=?2")?
        .query_map(params![scope, name], |row| row.get::<_, ItemRef>(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Forget the PR `url`, whose label the trigger removed.
pub fn forget(db: &Write<'_>, scope: &str, name: &str, url: &ItemRef) -> Result<()> {
    db.execute(
        "DELETE FROM trigger_consumptions WHERE scope=?1 AND name=?2 AND url=?3",
        params![scope, name, url],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
