use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::records::{ReviewKind, review_key};
use crate::{daemon::Records, reviews::ReviewId};

shoal_store::stored_record! {
    /// A review's reopen of a finding, which goes with the review and with
    /// the finding's thread.
    pub(crate) ReopenKind(Reopen) kind review_reopens {
        const REFERENCES: &'static [Reference<Reopen>] = &[
            Reference::kind::<ReviewKind>(
                "review",
                |reopen| Some(review_key(reopen.review_id)),
                OnRemove::Cascade,
            ),
            Reference::kind::<shoal_store::thread_numbers::ThreadNumberKind>(
                "thread",
                |reopen| Some(Key::new(reopen.thread_id.to_string())),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<Reopen>] = &[BY_REVIEW, BY_THREAD];

        fn key(reopen: &Reopen) -> Key {
            reopen_key(reopen.review_id, reopen.thread_id)
        }
    }
    schema = crate::SCHEMA;
    writer = ReopenWriter;
    samples = tests::reopens();
}

/// The reopens of each review.
const BY_REVIEW: Index<Reopen> = Index {
    name: "by_review",
    key: |reopen| Some(review_key(reopen.review_id)),
};

/// The reopens of each thread.
const BY_THREAD: Index<Reopen> = Index {
    name: "by_thread",
    key: |reopen| Some(Key::new(reopen.thread_id.to_string())),
};

fn reopen_key(review: ReviewId, thread: i64) -> Key {
    Key::of(&[&review.to_string(), &thread.to_string()])
}

/// A reopen: held with the reason its post gives, or posted.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reopen {
    review_id: ReviewId,
    thread_id: i64,
    /// The order the review reopened its threads in, which no other reopen
    /// takes.
    number: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

/// Hold, until running review `id` is submitted, its reopen of the finding
/// whose thread is `thread`, with the `reason` its post gives.
pub(crate) fn hold(tx: &Write<'_>, id: ReviewId, thread: i64, reason: &str) {
    let writer = ReopenWriter::new();
    let held = tx
        .state()
        .get::<ReopenKind>(&reopen_key(id, thread))
        .cloned();
    let number = match held {
        Some(held) => held.number,
        None => shoal_store::kind_ids::next(tx, &writer),
    };
    let reopen = Reopen {
        review_id: id,
        thread_id: thread,
        number,
        reason: Some(reason.to_owned()),
    };
    tx.put(&writer, reopen);
}

/// Post the reopens review `id` held in the threads of the workspace
/// `workspace`, dropping each whose thread is no longer a finding resolved
/// `fixed`.
pub(crate) fn post_held(
    tx: &Write<'_>,
    records: &dyn Records,
    id: ReviewId,
    (workspace, reviewer): (&SpaceId, &SpaceId),
) -> Result<()> {
    for (thread, reason) in held(&tx.state(), id) {
        let spaces = (workspace, reviewer);
        if (records.threads()).reopen_finding(tx, spaces, thread, &reason)? {
            mark_posted(tx, id, thread);
        } else {
            tx.remove(&ReopenWriter::new(), &reopen_key(id, thread));
        }
    }
    Ok(())
}

/// Record that review `id` posted its reopen of the thread `thread`.
fn mark_posted(tx: &Write<'_>, id: ReviewId, thread: i64) {
    let held = tx
        .state()
        .get::<ReopenKind>(&reopen_key(id, thread))
        .cloned();
    if let Some(reopen) = held {
        let posted = Reopen {
            reason: None,
            ..reopen
        };
        tx.put(&ReopenWriter::new(), posted);
    }
}

/// The reopens of review `id`, in the order it made them.
fn of_review(state: &State, id: ReviewId) -> Vec<&Reopen> {
    let mut reopens: Vec<&Reopen> = state
        .find::<ReopenKind>(&BY_REVIEW, &review_key(id))
        .collect();
    reopens.sort_by_key(|reopen| reopen.number);
    reopens
}

/// The threads whose reopens review `id` holds, each with its reason.
fn held(state: &State, id: ReviewId) -> Vec<(i64, String)> {
    (of_review(state, id).into_iter())
        .filter_map(|reopen| Some((reopen.thread_id, reopen.reason.clone()?)))
        .collect()
}

/// Drop every reopen of review `id`, held or posted.
pub(crate) fn drop_all(tx: &Write<'_>, id: ReviewId) {
    let state = tx.state();
    for reopen in of_review(&state, id) {
        tx.remove(&ReopenWriter::new(), &reopen_key(id, reopen.thread_id));
    }
}

/// The threads review `id` reopened or holds reopens of, in the order it
/// did.
pub(crate) fn threads(state: &State, id: ReviewId) -> Vec<i64> {
    (of_review(state, id).into_iter())
        .map(|reopen| reopen.thread_id)
        .collect()
}

/// The reviews that reopened the thread `thread`, or hold a reopen of it,
/// oldest first.
pub(crate) fn reviews_of(state: &State, thread: i64) -> Vec<ReviewId> {
    let mut reviews: Vec<ReviewId> = (state
        .find::<ReopenKind>(&BY_THREAD, &Key::new(thread.to_string())))
    .map(|reopen| reopen.review_id)
    .collect();
    reviews.sort();
    reviews
}

#[cfg(test)]
mod tests;
