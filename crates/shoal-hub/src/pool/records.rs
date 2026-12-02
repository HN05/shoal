//! The hub's store of its pool: a row per pooled task, with its holder,
//! pin and claim in columns, the task as it was sent, and when it entered
//! the pool in its record.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::{Claim, PoolEntry, PooledTask};
use shoal_store::{Write, records::Json};

use crate::{
    kept_messages::{self, KeptMessage},
    log,
    time::UnixTime,
};

shoal_store::stored_record! {
    /// When a task entered the pool, or last returned to it.
    PooledRecord(Pooled) in hub_pool.record;
    schema = crate::SCHEMA;
    samples = vec![Pooled { pooled_at: UnixTime::from_seconds(1_700_000_000) }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Pooled {
    pooled_at: UnixTime,
}

/// Keep `task` in the pool with `holder` as its holder, in place of what
/// the pool had of it while no machine claims it. A claimed task keeps its
/// claim and what its claimer took.
pub(super) fn put(
    tx: &Write<'_>,
    holder: &MemberId,
    task: &PooledTask,
    now: UnixTime,
) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_pool(space_id, holder, pinned, record, task)
         VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(space_id) DO UPDATE SET holder=excluded.holder,
            pinned=excluded.pinned, task=excluded.task
         WHERE claimed_by IS NULL",
        params![
            task.space,
            holder,
            task.pinned,
            Json::<PooledRecord>::new(Pooled { pooled_at: now }),
            kept_messages::column(task)?
        ],
    )?;
    Ok(())
}

/// Every pooled task, oldest in the pool first. A row another release
/// wrote is left out, as the hub's other kept messages are.
pub(super) fn entries(tx: &Connection) -> Result<Vec<PoolEntry>> {
    let entries =
        (readable_entries(tx)?.into_iter()).map(|(space, entry)| (entry.pooled_at, space, entry));
    Ok(oldest_first(entries.collect()))
}

/// Every pooled task this release reads, with its space; those it no
/// longer reads are logged and left out.
fn readable_entries(tx: &Connection) -> Result<Vec<(SpaceId, PoolEntry)>> {
    let mut statement = tx.prepare(
        "SELECT holder, record, claimed_by, claimed_at, task, space_id, withdrawn, ended
         FROM hub_pool",
    )?;
    let rows = statement.query_map([], entry)?;
    let mut entries = Vec::new();
    for row in rows {
        let (space, read) = row?;
        match read {
            Ok(entry) => entries.push((space, entry)),
            Err(error) => log!("hub: left out the pooled task of space {space}: {error:#}"),
        }
    }
    Ok(entries)
}

/// The items of `pooled` by when they entered the pool, then by space ID.
fn oldest_first<T>(mut pooled: Vec<(UnixTime, SpaceId, T)>) -> Vec<T> {
    pooled.sort_by(|(a_at, a, _), (b_at, b, _)| (a_at, a).cmp(&(b_at, b)));
    pooled.into_iter().map(|(.., item)| item).collect()
}

type ReadEntry = (SpaceId, Result<PoolEntry>);

fn entry(row: &Row<'_>) -> rusqlite::Result<ReadEntry> {
    let claimed_by: Option<MemberId> = row.get(2)?;
    let claimed_at: Option<UnixTime> = row.get(3)?;
    let kept: Json<KeptMessage> = row.get(4)?;
    let pooled_at = row.get::<_, Json<PooledRecord>>(1)?.into_inner().pooled_at;
    let (holder, withdrawn) = (row.get(0)?, row.get(6)?);
    let ended = row.get(7)?;
    let read = kept_messages::read::<PooledTask>(kept).map(|task| PoolEntry {
        task,
        holder,
        pooled_at,
        claim: claimed_by
            .zip(claimed_at)
            .map(|(machine, at)| Claim { machine, at }),
        withdrawn,
        ended,
    });
    Ok((row.get(5)?, read))
}

/// Record `machine`'s claim of the task of `space`, which only an
/// unclaimed task it is not pinned away from takes, returning the task and
/// its holder; none where it took no claim.
pub(super) fn claim(
    tx: &Write<'_>,
    space: &SpaceId,
    machine: &MemberId,
    now: UnixTime,
) -> Result<Option<(PooledTask, MemberId)>> {
    let claimed: Option<(Json<KeptMessage>, MemberId)> = tx
        .query_row(
            "UPDATE hub_pool SET claimed_by=?2, claimed_at=?3
             WHERE space_id=?1 AND claimed_by IS NULL AND (pinned IS NULL OR pinned=?2)
             RETURNING task, holder",
            params![space, machine, now],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((kept, holder)) = claimed else {
        return Ok(None);
    };
    Ok(Some((kept_messages::read(kept)?, holder)))
}

/// Return the task of `space` that `machine` claimed to the pool, with
/// `machine` as its holder, from `now`.
pub(super) fn unclaim(
    tx: &Write<'_>,
    space: &SpaceId,
    machine: &MemberId,
    now: UnixTime,
) -> Result<()> {
    if claims(tx, space, machine)? {
        repool(tx, space, machine, now)?;
    }
    Ok(())
}

/// Whether `machine` claimed the task of `space`, which has not ended.
fn claims(tx: &Connection, space: &SpaceId, machine: &MemberId) -> Result<bool> {
    shoal_store::exists(
        tx,
        "SELECT 1 FROM hub_pool WHERE space_id=?1 AND claimed_by=?2 AND ended=0",
        params![space, machine],
    )
}

/// Take the task of `space` out of the pool for `machine`. Its claimer
/// takes it out when it holds it too or its holder withdrew it; another
/// claimer marks it ended, for its holder to take out once it retired its
/// record, so the holder never starts it too. Its holder takes it out
/// while no machine claims it, or once it ended.
pub(super) fn unpool(tx: &Write<'_>, space: &SpaceId, machine: &MemberId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_pool WHERE space_id=?1 AND (
            (claimed_by=?2 AND (holder=?2 OR withdrawn=1))
            OR (holder=?2 AND (claimed_by IS NULL OR ended=1)))",
        params![space, machine],
    )?;
    tx.execute(
        "UPDATE hub_pool SET ended=1 WHERE space_id=?1 AND claimed_by=?2",
        params![space, machine],
    )?;
    Ok(())
}

/// Mark the task of `space` that `holder` holds withdrawn, while another
/// machine claims it.
pub(super) fn withdraw(tx: &Write<'_>, space: &SpaceId, holder: &MemberId) -> Result<()> {
    tx.execute(
        "UPDATE hub_pool SET withdrawn=1
         WHERE space_id=?1 AND holder=?2 AND claimed_by IS NOT NULL AND claimed_by IS NOT ?2",
        params![space, holder],
    )?;
    Ok(())
}

/// Return the tasks `member` claimed to the pool from `now`, with it as
/// their holder, as once it announced a sleep or a shutdown: it starts none
/// of them meanwhile. A takeover leaves their spaces to the pool, whose
/// claims record them again.
pub(crate) fn return_claims(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Result<()> {
    forget_busy_claims(tx, member)?;
    for space in claimed_by(tx, member)? {
        repool(tx, &space, member, now)?;
    }
    Ok(())
}

/// Forget that the dark machine `member` is busy with the tasks it claimed.
fn forget_busy_claims(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_dark_busy WHERE member_id=?1
            AND space_id IN (SELECT space_id FROM hub_pool WHERE claimed_by=?1 AND ended=0)",
        [member],
    )?;
    Ok(())
}

/// The spaces of the tasks `member` claimed that have not ended.
fn claimed_by(tx: &Connection, member: &MemberId) -> Result<Vec<SpaceId>> {
    let mut statement =
        tx.prepare("SELECT space_id FROM hub_pool WHERE claimed_by=?1 AND ended=0")?;
    let rows = statement.query_map([member], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Return the task of `space` to the pool from `now`, unclaimed, with
/// `holder` as its holder.
fn repool(tx: &Write<'_>, space: &SpaceId, holder: &MemberId, now: UnixTime) -> Result<()> {
    let pooled: Json<PooledRecord> = tx.query_row(
        "SELECT record FROM hub_pool WHERE space_id=?1",
        [space],
        |row| row.get(0),
    )?;
    let mut pooled = pooled.into_inner();
    pooled.pooled_at = now;
    tx.execute(
        "UPDATE hub_pool SET claimed_by=NULL, claimed_at=NULL, holder=?2, record=?3
         WHERE space_id=?1",
        params![space, holder, Json::<PooledRecord>::new(pooled)],
    )?;
    Ok(())
}

/// Return the tasks `member` claimed to the pool, as once the hub revoked
/// it, which then prepares none of them.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute(
        "UPDATE hub_pool SET claimed_by=NULL, claimed_at=NULL WHERE claimed_by=?1 AND ended=0",
        [member],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
