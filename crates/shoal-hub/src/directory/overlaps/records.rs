use std::collections::HashSet;

use anyhow::{Context as _, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use super::Overlap;
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) OverlapKind(StoredOverlap) kind hub_issue_overlaps {
        fn key(overlap: &StoredOverlap) -> Key {
            pair_key(&overlap.url, &overlap.first_id, &overlap.second_id)
        }
    }
    schema = crate::SCHEMA;
    writer = OverlapWriter;
    samples = tests::overlaps();
}

shoal_store::stored_record! {
    pub(crate) DeliveryKind(Delivered) kind hub_issue_overlap_deliveries {
        const REFERENCES: &'static [Reference<Delivered>] = &[Reference::kind::<OverlapKind>(
            "pair",
            |delivered| Some(pair_key(&delivered.url, &delivered.first_id, &delivered.second_id)),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<Delivered>] = &[BY_PAIR];

        fn key(delivered: &Delivered) -> Key {
            let (url, first, second) = (&delivered.url, &delivered.first_id, &delivered.second_id);
            Key::of(&[url, first.as_str(), second.as_str(), &delivered.recipient])
        }
    }
    schema = crate::SCHEMA;
    writer = DeliveryWriter;
    samples = tests::deliveries();
}

const BY_PAIR: Index<Delivered> = Index {
    name: "by_pair",
    key: |delivered| {
        Some(pair_key(
            &delivered.url,
            &delivered.first_id,
            &delivered.second_id,
        ))
    },
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredOverlap {
    url: String,
    first_id: SpaceId,
    second_id: SpaceId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    told: bool,
    #[serde(flatten)]
    attempt: Attempt,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct Delivered {
    url: String,
    first_id: SpaceId,
    second_id: SpaceId,
    recipient: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct Attempt {
    attempt: i64,
    attempted_at: UnixTime,
    /// Tells the pair's deliveries apart from
    /// those of the pair it finds again once it forgot this one.
    found_at: UnixTime,
}

impl Attempt {
    fn next(self, at: UnixTime) -> Self {
        Self {
            attempt: self.attempt + 1,
            attempted_at: at,
            ..self
        }
    }

    fn claimed(self, reserved: i64, begun: UnixTime) -> Option<Self> {
        (self.attempt == reserved).then(|| self.next(begun))
    }
}

fn pair_key(url: &str, first: &SpaceId, second: &SpaceId) -> Key {
    Key::of(&[url, first.as_str(), second.as_str()])
}

fn key_of(overlap: &Overlap) -> Key {
    let (first, second) = pair(overlap);
    pair_key(&overlap.url, first, second)
}

pub(super) fn reserve_new(tx: &Write<'_>, overlap: &Overlap) -> bool {
    if tx.state().get::<OverlapKind>(&key_of(overlap)).is_some() {
        return false;
    }
    let (first, second) = pair(overlap);
    let stored = StoredOverlap {
        url: overlap.url.clone(),
        first_id: first.clone(),
        second_id: second.clone(),
        told: false,
        attempt: Attempt {
            attempt: 0,
            attempted_at: overlap.found_at,
            found_at: overlap.found_at,
        },
    };
    tx.put(&OverlapWriter::new(), stored);
    true
}

type Pair = (String, SpaceId, SpaceId);

pub(super) fn stale_pending(state: &State, before: UnixTime) -> Vec<Pair> {
    begun_before(pending_pairs(state), before)
}

fn pending_pairs(state: &State) -> Vec<(Pair, Attempt)> {
    (state.all::<OverlapKind>())
        .filter(|stored| !stored.told)
        .map(|stored| {
            let pair = (
                stored.url.clone(),
                stored.first_id.clone(),
                stored.second_id.clone(),
            );
            (pair, stored.attempt)
        })
        .collect()
}

fn begun_before<T>(pending: Vec<(T, Attempt)>, before: UnixTime) -> Vec<T> {
    (pending.into_iter())
        .filter(|(_, attempt)| attempt.attempted_at < before)
        .map(|(pair, _)| pair)
        .collect()
}

pub(super) fn claim(tx: &Write<'_>, overlap: &Overlap, begun: UnixTime) -> bool {
    let state = tx.state();
    let pending = (state.get::<OverlapKind>(&key_of(overlap))).filter(|stored| !stored.told);
    let Some(pending) = pending else {
        return false;
    };
    let Some(claimed) = pending.attempt.claimed(overlap.attempt, begun) else {
        return false;
    };
    let stored = StoredOverlap {
        attempt: claimed,
        ..pending.clone()
    };
    tx.put(&OverlapWriter::new(), stored);
    true
}

pub(super) fn retry(tx: &Write<'_>, overlap: &Overlap, now: UnixTime) -> Result<(i64, UnixTime)> {
    let state = tx.state();
    let stored = (state.get::<OverlapKind>(&key_of(overlap)))
        .with_context(|| format!("the hub keeps no pair of {}", overlap.url))?;
    let next = stored.attempt.next(now);
    let stored = StoredOverlap {
        attempt: next,
        ..stored.clone()
    };
    tx.put(&OverlapWriter::new(), stored);
    Ok((next.attempt, next.found_at))
}

pub(super) fn forget(tx: &Write<'_>, url: &str, first: &SpaceId, second: &SpaceId) {
    tx.remove(&OverlapWriter::new(), &pair_key(url, first, second));
}

pub(super) fn delivered(state: &State, overlap: &Overlap) -> HashSet<String> {
    (state.find::<DeliveryKind>(&BY_PAIR, &key_of(overlap)))
        .map(|delivered| delivered.recipient.clone())
        .collect()
}

pub(super) fn record_delivered(tx: &Write<'_>, overlap: &Overlap, recipient: &str) {
    if tx.state().get::<OverlapKind>(&key_of(overlap)).is_none() {
        return;
    }
    let (first, second) = pair(overlap);
    let delivered = Delivered {
        url: overlap.url.clone(),
        first_id: first.clone(),
        second_id: second.clone(),
        recipient: recipient.to_owned(),
    };
    tx.put(&DeliveryWriter::new(), delivered);
}

pub(super) fn record_told(tx: &Write<'_>, overlap: &Overlap) {
    let state = tx.state();
    let Some(stored) = state.get::<OverlapKind>(&key_of(overlap)) else {
        return;
    };
    let told = StoredOverlap {
        told: true,
        ..stored.clone()
    };
    tx.put(&OverlapWriter::new(), told);
}

fn pair(overlap: &Overlap) -> (&SpaceId, &SpaceId) {
    let (a, b) = (
        &overlap.reported.listed.space.id,
        &overlap.other.listed.space.id,
    );
    super::ordered(a, b)
}

#[cfg(test)]
mod tests;
