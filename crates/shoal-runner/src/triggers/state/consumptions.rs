//! The PRs whose label request a run of a consuming `pull_request` trigger
//! took, kept until a pass sees the label gone.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::triggers::{RunOutcome, TriggerRun};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// When a run took a PR's label request, beside its trigger and the
    /// PR's URL.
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

/// Keep the PR of `run`, of the trigger `name` of `scope`, when the run
/// took its request. The run's own transaction keeps it, so a crash leaves
/// either both or neither.
pub fn keep_taken(db: &Write<'_>, scope: &str, name: &str, run: &TriggerRun) -> Result<()> {
    let Some(url) = run.item.as_ref().filter(|_| took_request(run.outcome)) else {
        return Ok(());
    };
    let record = Json::<TakenRecord>::new(StoredTaken { taken_at: run.at });
    db.execute(
        "INSERT INTO trigger_consumptions(scope,name,url,record) VALUES (?1,?2,?3,?4)
            ON CONFLICT(scope,name,url) DO UPDATE SET record=excluded.record",
        params![scope, name, url, record],
    )?;
    Ok(())
}

/// The PRs of `labelled`, which carry the label of the trigger `name` of
/// `scope` now, whose request a run took. A kept PR no longer among them is
/// forgotten: its label went, so its next addition is a request of its own.
pub fn settle(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    labelled: &HashSet<ItemRef>,
) -> Result<HashSet<ItemRef>> {
    let kept = db
        .prepare("SELECT url FROM trigger_consumptions WHERE scope=?1 AND name=?2")?
        .query_map(params![scope, name], |row| row.get::<_, ItemRef>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    let (taken, gone): (HashSet<_>, HashSet<_>) =
        kept.into_iter().partition(|url| labelled.contains(url));
    for url in &gone {
        forget(db, scope, name, url)?;
    }
    Ok(taken)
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
