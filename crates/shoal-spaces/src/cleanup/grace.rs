//! Grace periods of unattended removals, stored so that restarts keep them.
use crate::Spaces;
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Kind, OnRemove, Reference};
use shoal_store::{Key, State, Write};
use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// The grace period of a space's unattended removal, which goes with
    /// the space.
    pub(crate) GraceKind(Grace) kind cleanup_grace {
        const REFERENCES: &'static [Reference<Grace>] = &[Reference::table(
            "space",
            ("spaces", "id"),
            |grace| Some(Key::new(grace.space_id.as_str())),
            OnRemove::Cascade,
        )];

        fn key(grace: &Grace) -> Key {
            Key::new(grace.space_id.as_str())
        }

        fn space(grace: &Grace) -> Option<SpaceId> {
            Some(grace.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = GraceWriter;
    samples = tests::graces();
}

/// A grace period, by when it ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Grace {
    space_id: SpaceId,
    cleanup_at: UnixTime,
}

/// The spaces whose grace periods the cleanup pass under way has claimed.
/// It stays in memory: a restart starts a new pass, which claims them
/// again.
#[derive(Default)]
pub struct GracePass(Mutex<HashSet<SpaceId>>);

impl GracePass {
    fn claimed(&self) -> MutexGuard<'_, HashSet<SpaceId>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Spaces {
    /// Starts the grace period now when none runs, and records that this
    /// pass still wants to remove the space.
    pub async fn claim_grace(&self, id: &SpaceId, grace: Duration) -> Result<UnixTime> {
        let (id, pass) = (id.to_owned(), self.grace_pass.clone());
        let cleanup_at = UnixTime::now() + grace;
        self.store
            .write(move |db| {
                pass.claimed().insert(id.clone());
                Ok(claim(db, &id, cleanup_at))
            })
            .await
    }

    /// None while no grace period runs.
    pub fn cleanup_at(&self, id: &SpaceId) -> Option<UnixTime> {
        cleanup_at(&self.store.state(), id)
    }

    /// Each removal attempt in the pass claims its grace period again.
    pub fn begin_grace_pass(&self) {
        self.grace_pass.claimed().clear();
    }

    /// Those spaces stopped qualifying, so a later attempt starts a new
    /// grace period. Reads the pass's claims in its write, which claims
    /// make one at a time with it.
    pub async fn end_unclaimed_grace(&self) -> Result<()> {
        let pass = self.grace_pass.clone();
        self.store
            .write(move |db| {
                let claimed = pass.claimed();
                for grace in db.state().all::<GraceKind>() {
                    if !claimed.contains(&grace.space_id) {
                        db.remove(&GraceWriter::new(), &GraceKind::key(grace));
                    }
                }
                Ok(())
            })
            .await
    }

    /// End the grace period of the space `id` that runs.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn end_grace(&self, id: &SpaceId) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |db| {
                let Some(grace) = db.state().get::<GraceKind>(&Key::new(id.as_str())).cloned()
                else {
                    return Ok(());
                };
                let cleanup_at = UnixTime::from_seconds(0);
                db.put(
                    &GraceWriter::new(),
                    Grace {
                        cleanup_at,
                        ..grace
                    },
                );
                Ok(())
            })
            .await
    }
}

/// Start the grace period of the space `id`, which ends at `ends_at`,
/// unless one runs, and return when the one that runs ends.
fn claim(db: &Write<'_>, id: &SpaceId, ends_at: UnixTime) -> UnixTime {
    if let Some(cleanup_at) = cleanup_at(&db.state(), id) {
        return cleanup_at;
    }
    let grace = Grace {
        space_id: id.clone(),
        cleanup_at: ends_at,
    };
    db.put(&GraceWriter::new(), grace);
    ends_at
}

fn cleanup_at(state: &State, id: &SpaceId) -> Option<UnixTime> {
    let grace = state.get::<GraceKind>(&Key::new(id.as_str()))?;
    Some(grace.cleanup_at)
}

#[cfg(test)]
mod tests;
