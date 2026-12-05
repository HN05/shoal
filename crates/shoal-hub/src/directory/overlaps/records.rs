//! The hub's rows of the overlapping pairs it tells of, and of whom each
//! pair's alerts reached.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use super::Overlap;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A pair's delivery: which attempt it is, when it began and when the
    /// hub found the pair.
    AttemptRecord(Attempt) in hub_issue_overlaps.record;
    schema = crate::SCHEMA;
    samples = tests::attempts();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct Attempt {
    attempt: i64,
    attempted_at: UnixTime,
    /// When the hub found the pair, which tells its deliveries apart from
    /// those of the pair it finds again once it forgot this one.
    found_at: UnixTime,
}

impl Attempt {
    /// The attempt after this one, begun `at`.
    fn next(self, at: UnixTime) -> Self {
        Self {
            attempt: self.attempt + 1,
            attempted_at: at,
            ..self
        }
    }

    /// The attempt a delivery of `reserved` that begins `begun` claims, if
    /// `reserved` is still this one: another delivery claimed it since
    /// otherwise.
    fn claimed(self, reserved: i64, begun: UnixTime) -> Option<Self> {
        (self.attempt == reserved).then(|| self.next(begun))
    }
}

/// Reserve the pair of `overlap`, found at its `found_at`, for its first
/// delivery, returning whether the hub had not known it.
pub(super) fn reserve_new(tx: &Write<'_>, overlap: &Overlap) -> Result<bool> {
    let (first, second) = pair(overlap);
    let first_attempt = Attempt {
        attempt: 0,
        attempted_at: overlap.found_at,
        found_at: overlap.found_at,
    };
    let added = tx.execute(
        "INSERT OR IGNORE INTO hub_issue_overlaps(url,first_id,second_id,record)
            VALUES (?1,?2,?3,?4)",
        params![
            overlap.url,
            first,
            second,
            Json::<AttemptRecord>::new(first_attempt)
        ],
    )?;
    Ok(added > 0)
}

/// An overlap's issue URL and the IDs of its pair of spaces.
type Pair = (String, SpaceId, SpaceId);

/// The pending pairs whose delivery began before `before`.
pub(super) fn stale_pending(db: &Connection, before: UnixTime) -> Result<Vec<Pair>> {
    Ok(begun_before(pending_pairs(db)?, before))
}

/// Each pair not told yet, with its attempt.
fn pending_pairs(db: &Connection) -> Result<Vec<(Pair, Attempt)>> {
    let mut statement =
        db.prepare("SELECT url,first_id,second_id,record FROM hub_issue_overlaps WHERE told=0")?;
    let rows = statement.query_map([], |row| {
        let attempt = row.get::<_, Json<AttemptRecord>>(3)?.into_inner();
        Ok(((row.get(0)?, row.get(1)?, row.get(2)?), attempt))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The pairs of `pending` whose attempt began before `before`.
fn begun_before<T>(pending: Vec<(T, Attempt)>, before: UnixTime) -> Vec<T> {
    (pending.into_iter())
        .filter(|(_, attempt)| attempt.attempted_at < before)
        .map(|(pair, _)| pair)
        .collect()
}

/// Claim `overlap`'s pending pair for a delivery that begins `begun`,
/// returning whether it is still the attempt its report reserved: another
/// delivery claimed it since, or it was told, otherwise.
pub(super) fn claim(tx: &Write<'_>, overlap: &Overlap, begun: UnixTime) -> Result<bool> {
    let claimed = pending(tx, overlap)?.and_then(|pending| pending.claimed(overlap.attempt, begun));
    let Some(claimed) = claimed else {
        return Ok(false);
    };
    record_attempt(tx, overlap, claimed)?;
    Ok(true)
}

/// The attempt of `overlap`'s pair while it is not told yet.
fn pending(tx: &Connection, overlap: &Overlap) -> Result<Option<Attempt>> {
    let (first, second) = pair(overlap);
    let pending: Option<Json<AttemptRecord>> = tx
        .query_row(
            "SELECT record FROM hub_issue_overlaps
                WHERE url=?1 AND first_id=?2 AND second_id=?3 AND told=0",
            params![overlap.url, first, second],
            |row| row.get(0),
        )
        .optional()?;
    Ok(pending.map(Json::into_inner))
}

/// Reserve `overlap`'s pending pair `now` for another attempt, returning
/// the attempt it is and when the hub found the pair.
pub(super) fn retry(tx: &Write<'_>, overlap: &Overlap, now: UnixTime) -> Result<(i64, UnixTime)> {
    let next = attempt(tx, overlap)?.next(now);
    record_attempt(tx, overlap, next)?;
    Ok((next.attempt, next.found_at))
}

/// The attempt of `overlap`'s pair, told or not.
fn attempt(tx: &Connection, overlap: &Overlap) -> Result<Attempt> {
    let (first, second) = pair(overlap);
    let attempt: Json<AttemptRecord> = tx.query_row(
        "SELECT record FROM hub_issue_overlaps WHERE url=?1 AND first_id=?2 AND second_id=?3",
        params![overlap.url, first, second],
        |row| row.get(0),
    )?;
    Ok(attempt.into_inner())
}

fn record_attempt(tx: &Write<'_>, overlap: &Overlap, attempt: Attempt) -> Result<()> {
    let (first, second) = pair(overlap);
    tx.execute(
        "UPDATE hub_issue_overlaps SET record=?4 WHERE url=?1 AND first_id=?2 AND second_id=?3",
        params![
            overlap.url,
            first,
            second,
            Json::<AttemptRecord>::new(attempt)
        ],
    )?;
    Ok(())
}

pub(super) fn forget(tx: &Write<'_>, url: &str, first: &SpaceId, second: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_issue_overlaps WHERE url=?1 AND first_id=?2 AND second_id=?3",
        params![url, first, second],
    )?;
    tx.execute(
        "DELETE FROM hub_issue_overlap_deliveries WHERE url=?1 AND first_id=?2 AND second_id=?3",
        params![url, first, second],
    )?;
    Ok(())
}

/// The recipients the pair of `overlap` reached.
pub(super) fn delivered(db: &Connection, overlap: &Overlap) -> Result<HashSet<String>> {
    let (first, second) = pair(overlap);
    Ok(db
        .prepare(
            "SELECT recipient FROM hub_issue_overlap_deliveries
                WHERE url=?1 AND first_id=?2 AND second_id=?3",
        )?
        .query_map(params![overlap.url, first, second], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Record that `recipient` received its alert of `overlap`.
pub(super) fn record_delivered(tx: &Write<'_>, overlap: &Overlap, recipient: &str) -> Result<()> {
    let (first, second) = pair(overlap);
    tx.execute(
        "INSERT OR IGNORE INTO hub_issue_overlap_deliveries(url,first_id,second_id,recipient)
            VALUES (?1,?2,?3,?4)",
        params![overlap.url, first, second, recipient],
    )?;
    Ok(())
}

/// Record that the pair of `overlap` heard of it.
pub(super) fn record_told(tx: &Write<'_>, overlap: &Overlap) -> Result<()> {
    let (first, second) = pair(overlap);
    tx.execute(
        "UPDATE hub_issue_overlaps SET told=1 WHERE url=?1 AND first_id=?2 AND second_id=?3",
        params![overlap.url, first, second],
    )?;
    Ok(())
}

/// The space IDs of `overlap`'s pair, in order.
fn pair(overlap: &Overlap) -> (&SpaceId, &SpaceId) {
    let (a, b) = (
        &overlap.reported.listed.space.id,
        &overlap.other.listed.space.id,
    );
    super::ordered(a, b)
}

#[cfg(test)]
mod tests;
