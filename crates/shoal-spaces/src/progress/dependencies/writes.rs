//! The dependencies Shoal is writing, recorded before it asks the forge,
//! so a write the forge took before a crash counts as Shoal's when the
//! retry finds it there.

use std::collections::BTreeSet;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::{Key, Read, State, Write};

use super::Pair;
use crate::progress::rows;

shoal_store::stored_record! {
    /// A dependency Shoal asked the forge to write without recording its
    /// answer.
    pub(crate) AttemptKind(Attempt) kind blocker_dependency_writes {
        fn key(attempt: &Attempt) -> Key {
            key(&attempt.issue, &attempt.blocker)
        }
    }
    schema = crate::SCHEMA;
    writer = AttemptWriter;
    samples = tests::attempts();
}

/// An attempt, by the URLs of the issue and its blocker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Attempt {
    issue: String,
    blocker: String,
}

fn key(issue: &str, blocker: &str) -> Key {
    Key::of(&[issue, blocker])
}

/// Whether Shoal asked the forge to write `pair` without recording its
/// answer.
pub(super) fn attempted(state: &State, pair: &Pair) -> bool {
    (state.get::<AttemptKind>(&key(&pair.issue, &pair.blocker))).is_some()
}

pub(super) fn attempt(db: &Write<'_>, pair: &Pair) {
    let attempt = Attempt {
        issue: pair.issue.clone(),
        blocker: pair.blocker.clone(),
    };
    db.put(&AttemptWriter::new(), attempt);
}

/// Forget the attempts at `pairs`, whose answers are recorded.
pub(super) fn forget<'a>(db: &Write<'_>, pairs: impl IntoIterator<Item = &'a Pair>) {
    for pair in pairs {
        db.remove(&AttemptWriter::new(), &key(&pair.issue, &pair.blocker));
    }
}

/// The attempts no blocker of any space waits for any longer, as a
/// blocker that went while its dependency was written leaves.
pub(super) fn orphans(db: &Read<'_>) -> Result<BTreeSet<Pair>> {
    let attempts: BTreeSet<Pair> = (db.state().all::<AttemptKind>())
        .map(|attempt| Pair::read(attempt.issue.clone(), attempt.blocker.clone()))
        .collect();
    Ok(&attempts - &rows::waiting_dependencies(db.state()))
}

/// Forget the attempt at `pair` while it is still an orphan and queue the
/// removal of what it may have written: Shoal asked the forge for it and
/// never heard back. The caller claims the issue's dependencies, so no
/// write that would answer it is under way.
pub(super) fn abandon_orphan(db: &Write<'_>, pair: &Pair) -> Result<()> {
    if !orphans(&db.read())?.contains(pair) {
        return Ok(());
    }
    let abandoned = BTreeSet::from([pair.clone()]);
    forget(db, &abandoned);
    super::removals::queue(db, &abandoned);
    Ok(())
}

#[cfg(test)]
mod tests;
