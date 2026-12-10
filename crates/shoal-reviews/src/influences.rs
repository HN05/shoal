use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::callers::{Caller, Requester as _};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::time::UnixTime;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::reviews::{InfluenceKind, ReviewId};
use crate::{Reviews, daemon::Daemon, store};

shoal_store::stored_record! {
    /// What parties other than the user did to a reviewer, which goes with
    /// the reviewer's space.
    pub(crate) InfluencesKind(StoredInfluences) kind reviewer_influences {
        const REFERENCES: &'static [Reference<StoredInfluences>] = &[Reference::table(
            "reviewer",
            ("spaces", "id"),
            |influences| Some(Key::new(influences.reviewer.as_str())),
            OnRemove::Cascade,
        )];

        fn key(influences: &StoredInfluences) -> Key {
            Key::new(influences.reviewer.as_str())
        }

        fn space(influences: &StoredInfluences) -> Option<SpaceId> {
            Some(influences.reviewer.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = InfluencesWriter;
    samples = tests::influences();
}

impl Reviews {
    /// Record that `caller` influenced the agent of the space `selector`
    /// names as `kind`, when that space is a reviewer's: before the request
    /// acts, so a crash never leaves its effect unrecorded. The user's
    /// requests, and a reviewer's on its own space, influence nothing. A
    /// space this machine does not run is left to the machine that does,
    /// where the request goes.
    pub async fn record_influence(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        kind: InfluenceKind,
    ) -> Result<()> {
        if !caller.influences_reviewers() {
            return Ok(());
        }
        let Ok(space) = daemon.spaces().selected_space(selector).await else {
            return Ok(());
        };
        self.record_influence_on(caller, &space.id, kind).await
    }

    /// Record that `caller` influenced the agent of the space `id` as
    /// `kind`, as [`Self::record_influence`] does.
    pub async fn record_influence_on(
        &self,
        caller: &Caller,
        id: &SpaceId,
        kind: InfluenceKind,
    ) -> Result<()> {
        if !caller.influences_reviewers() || caller.space_id == *id {
            return Ok(());
        }
        let reviewer = id.clone();
        if !(self.store.read(move |db| store::is_reviewer(db, &reviewer))).await? {
            return Ok(());
        }
        let (reviewer, by, at) = (id.clone(), caller.space_id.clone(), UnixTime::now());
        self.store
            .write(move |tx| {
                let review = store::reviewing(tx, &reviewer)?;
                let influence = StoredInfluence {
                    kind,
                    by,
                    at,
                    review,
                };
                record(tx, &reviewer, influence);
                Ok(())
            })
            .await
    }
}

/// The influences on one reviewer, oldest first.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredInfluences {
    reviewer: SpaceId,
    influences: Vec<StoredInfluence>,
}

/// One influence: how, by which space, when, and the review the reviewer
/// was writing then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredInfluence {
    pub kind: InfluenceKind,
    pub by: SpaceId,
    pub at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ReviewId>,
}

/// Record `influence` on the reviewer in the space `reviewer`.
pub(crate) fn record(tx: &Write<'_>, reviewer: &SpaceId, influence: StoredInfluence) {
    let mut influences = of_reviewer(&tx.state(), reviewer);
    influences.push(influence);
    let record = StoredInfluences {
        reviewer: reviewer.clone(),
        influences,
    };
    tx.put(&InfluencesWriter::new(), record);
}

/// The influences on the reviewer in the space `reviewer`, oldest first.
pub(crate) fn of_reviewer(state: &State, reviewer: &SpaceId) -> Vec<StoredInfluence> {
    (state.get::<InfluencesKind>(&Key::new(reviewer.as_str())))
        .map(|record| record.influences.clone())
        .unwrap_or_default()
}

/// Whether anyone but the user influenced the reviewer in the space
/// `reviewer`, which a request then never wakes again.
pub(crate) fn influenced(state: &State, reviewer: &SpaceId) -> bool {
    state
        .get::<InfluencesKind>(&Key::new(reviewer.as_str()))
        .is_some()
}

/// Of `influences`, those made while the reviewer wrote review `review`.
pub(crate) fn during(
    influences: Vec<StoredInfluence>,
    review: ReviewId,
) -> impl Iterator<Item = StoredInfluence> {
    (influences.into_iter()).filter(move |influence| influence.review == Some(review))
}

#[cfg(test)]
mod tests;
