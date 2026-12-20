use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::triggers::{RunOutcome, TriggerRun};
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use super::records::trigger_key;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A taken request is kept from the firing that takes it, before its
    /// launch, until a pass sees the label gone.
    pub(crate) TakenKind(StoredTaken) kind trigger_consumptions {
        const INDEXES: &'static [Index<StoredTaken>] = &[BY_TRIGGER, BY_SCOPE];

        fn key(taken: &StoredTaken) -> Key {
            taken_key(&taken.scope, &taken.name, &taken.url)
        }
    }
    schema = crate::SCHEMA;
    writer = TakenWriter;
    samples = tests::taken();
}

const BY_TRIGGER: Index<StoredTaken> = Index {
    name: "by_trigger",
    key: |taken| Some(trigger_key(&taken.scope, &taken.name)),
};

const BY_SCOPE: Index<StoredTaken> = Index {
    name: "by_scope",
    key: |taken| Some(Key::new(taken.scope.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredTaken {
    scope: String,
    name: String,
    url: ItemRef,
    taken_at: UnixTime,
}

fn taken_key(scope: &str, name: &str, url: &ItemRef) -> Key {
    Key::of(&[scope, name, url.url()])
}

/// A run that failed or was skipped leaves the label, and the next pass fires
/// again.
pub fn took_request(outcome: RunOutcome) -> bool {
    match outcome {
        RunOutcome::Started
        | RunOutcome::Continued
        | RunOutcome::Queued
        | RunOutcome::Launching
        | RunOutcome::Duplicate => true,
        RunOutcome::Skipped | RunOutcome::Failed => false,
    }
}

/// In the transaction that records the firing's run, before its launch: the run
/// then launches the request once, or gives it back.
pub fn take(tx: &Write<'_>, scope: &str, name: &str, url: &ItemRef, at: UnixTime) {
    let taken = StoredTaken {
        scope: scope.to_owned(),
        name: name.to_owned(),
        url: url.clone(),
        taken_at: at,
    };
    tx.put(&TakenWriter::new(), taken);
}

/// In the transaction that records the run, so the next pass fires again.
pub fn settle_run(tx: &Write<'_>, scope: &str, name: &str, run: &TriggerRun) {
    if let Some(url) = &run.item
        && !took_request(run.outcome)
    {
        forget(tx, scope, name, url);
    }
}

pub fn taken(state: &State, scope: &str, name: &str) -> HashSet<ItemRef> {
    (state.find::<TakenKind>(&BY_TRIGGER, &trigger_key(scope, name)))
        .map(|taken| taken.url.clone())
        .collect()
}

pub fn forget(tx: &Write<'_>, scope: &str, name: &str, url: &ItemRef) {
    tx.remove(&TakenWriter::new(), &taken_key(scope, name, url));
}

pub(crate) fn forget_scope(tx: &Write<'_>, scope: &str) {
    let state = tx.state();
    for taken in state.find::<TakenKind>(&BY_SCOPE, &Key::new(scope)) {
        tx.remove(
            &TakenWriter::new(),
            &taken_key(scope, &taken.name, &taken.url),
        );
    }
}

#[cfg(test)]
mod tests;
