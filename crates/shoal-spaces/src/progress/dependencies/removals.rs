//! The dependencies Shoal wrote that no blocker ties any longer, queued in
//! the transaction that removed their blockers until the forge removes
//! them, so a crash between the two leaves none behind. A removal the forge
//! has started on is no blocker's to take over.
use std::collections::BTreeSet;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::{Key, State, Write};

use super::Pair;
use crate::progress::rows;

shoal_store::stored_record! {
    /// A queued removal of a dependency Shoal wrote.
    pub(crate) RemovalKind(Removal) kind blocker_dependency_removals {
        fn key(removal: &Removal) -> Key {
            key(&removal.issue, &removal.blocker)
        }
    }
    schema = crate::SCHEMA;
    writer = RemovalWriter;
    samples = tests::removals();
}

/// A queued removal, by the URLs of the issue and its blocker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Removal {
    issue: String,
    blocker: String,
    /// The forge has started on it, so no blocker takes it over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    started: bool,
}

impl Removal {
    fn pair(&self) -> Pair {
        Pair::read(self.issue.clone(), self.blocker.clone())
    }
}

fn key(issue: &str, blocker: &str) -> Key {
    Key::of(&[issue, blocker])
}

/// Where a queued removal stands as the forge is about to remove it.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    /// Started: no blocker takes the dependency over until it is removed.
    Removing,
    /// A blocker ties the dependency again, which takes it over.
    Tied,
    /// It is no longer queued.
    Gone,
}

/// The queued removals the forge has not started on.
pub fn queued(state: &State) -> BTreeSet<Pair> {
    let removals = state
        .all::<RemovalKind>()
        .filter(|removal| !removal.started);
    removals.map(Removal::pair).collect()
}

/// Every queued removal, started or not.
pub(super) fn all(state: &State) -> BTreeSet<Pair> {
    state.all::<RemovalKind>().map(Removal::pair).collect()
}

/// Queue the removals of `pairs`, keeping one already queued as it stands.
pub fn queue(db: &Write<'_>, pairs: &BTreeSet<Pair>) {
    let state = db.state();
    for pair in pairs {
        if state
            .get::<RemovalKind>(&key(&pair.issue, &pair.blocker))
            .is_none()
        {
            let removal = Removal {
                issue: pair.issue.clone(),
                blocker: pair.blocker.clone(),
                started: false,
            };
            db.put(&RemovalWriter::new(), removal);
        }
    }
}

/// Forget the removals of `pairs`, done or taken over.
pub fn forget(db: &Write<'_>, pairs: &BTreeSet<Pair>) {
    for pair in pairs {
        db.remove(&RemovalWriter::new(), &key(&pair.issue, &pair.blocker));
    }
}

/// Start the removal of `pair` unless a blocker of any space ties it
/// again, which leaves it queued for that blocker to take over.
pub(super) fn start(db: &Write<'_>, pair: &Pair) -> Result<Start> {
    let Some(queued) = db
        .state()
        .get::<RemovalKind>(&key(&pair.issue, &pair.blocker))
        .cloned()
    else {
        return Ok(Start::Gone);
    };
    let tied = rows::tied_dependencies(&db.state()).contains(pair);
    let started = !tied;
    db.put(&RemovalWriter::new(), Removal { started, ..queued });
    Ok(if tied { Start::Tied } else { Start::Removing })
}

#[cfg(test)]
mod tests;
