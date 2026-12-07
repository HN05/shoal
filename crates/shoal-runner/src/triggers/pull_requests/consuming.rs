//! The PRs whose label a consuming `pull_request` trigger fired for and has
//! not yet seen gone, in the store, and what a pass does for a PR that
//! carries the label.
use std::collections::{HashMap, HashSet};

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
    /// When the trigger began to consume a PR's label, beside its trigger
    /// and the PR's URL.
    ConsumingRecord(StoredConsuming) in trigger_consumptions.record;
    schema = crate::SCHEMA;
    samples = tests::consuming();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredConsuming {
    since: UnixTime,
}

/// What a pass does for a PR that carries the label a trigger consumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Fire for the PR: no run took this addition of the label yet.
    Fire,
    /// Only remove the label, which a run since `since` took.
    Remove,
}

/// What a pass does for the PR `url`, which carries the label: remove it
/// when a run of `runs` for the PR took the request since the trigger began
/// to consume it, else fire, as after a crash before its run was recorded.
pub fn step(url: &ItemRef, since: Option<UnixTime>, runs: &[TriggerRun]) -> Step {
    let Some(since) = since else {
        return Step::Fire;
    };
    let taken = (runs.iter())
        .any(|run| run.item.as_ref() == Some(url) && run.at >= since && took_request(run.outcome));
    match taken {
        true => Step::Remove,
        false => Step::Fire,
    }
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

/// When the trigger `name` of `scope` began to consume the label of each
/// PR of `labelled`, which carry it now. A PR no longer among them is
/// forgotten: its label went, so its next addition is a request of its own.
pub fn settle(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    labelled: &HashSet<ItemRef>,
) -> Result<HashMap<ItemRef, UnixTime>> {
    let kept = db
        .prepare("SELECT url,record FROM trigger_consumptions WHERE scope=?1 AND name=?2")?
        .query_map(params![scope, name], |row| {
            let stored = row.get::<_, Json<ConsumingRecord>>(1)?.into_inner();
            Ok((row.get::<_, ItemRef>(0)?, stored.since))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    let (consuming, gone): (HashMap<_, _>, HashMap<_, _>) = kept
        .into_iter()
        .partition(|(url, _)| labelled.contains(url));
    for url in gone.keys() {
        end(db, scope, name, url)?;
    }
    Ok(consuming)
}

/// Record that the trigger `name` of `scope` consumes the label of the PR
/// `url` from `now` on, before it fires for it.
pub fn begin(db: &Write<'_>, scope: &str, name: &str, url: &ItemRef, now: UnixTime) -> Result<()> {
    let record = Json::<ConsumingRecord>::new(StoredConsuming { since: now });
    db.execute(
        "INSERT INTO trigger_consumptions(scope,name,url,record) VALUES (?1,?2,?3,?4)
            ON CONFLICT(scope,name,url) DO UPDATE SET record=excluded.record",
        params![scope, name, url, record],
    )?;
    Ok(())
}

/// Forget the PR `url`, whose label the trigger removed.
pub fn end(db: &Write<'_>, scope: &str, name: &str, url: &ItemRef) -> Result<()> {
    db.execute(
        "DELETE FROM trigger_consumptions WHERE scope=?1 AND name=?2 AND url=?3",
        params![scope, name, url],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
