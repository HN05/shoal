//! The hub's store of its pool: a row per pooled start, the only record of
//! its space, with its number and grant in columns, the task as it was
//! sent, and when it entered the pool in its record.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_core::refusal::{Reason, Refusal};
use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::hub::pool::{Grant, PoolEntry, PooledTask, PooledWork};
use shoal_store::{Write, records::Json};

use crate::{
    kept_messages::{self, KeptMessage},
    log,
    time::UnixTime,
};

shoal_store::stored_record! {
    /// When a task entered the pool.
    PooledRecord(Pooled) in hub_pool.record;
    schema = crate::SCHEMA;
    samples = vec![Pooled { pooled_at: UnixTime::from_seconds(1_700_000_000) }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Pooled {
    pooled_at: UnixTime,
}

/// What became of a task sent to the pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Put {
    /// The pool keeps it from `now`, ungranted.
    Kept,
    /// Another machine than the sender claimed it, so the pool keeps the
    /// task it granted, or records the space now.
    Granted,
    /// The sender sent it before, and retries after a lost answer: the
    /// pool keeps what it has of it, if anything, as a cancel or a claim
    /// left it.
    Repeated,
}

/// Keep `task`, which `sender` sends, in the pool from `now`, ungranted, in
/// place of what the pool had of it, unless another machine than `sender`
/// claimed it or records its space. The task's number is the one the pool holds for it.
pub(super) fn put(
    tx: &Write<'_>,
    sender: &MemberId,
    task: &PooledTask,
    now: UnixTime,
) -> Result<Put> {
    if sent_before(tx, sender, &task.space)? {
        return Ok(Put::Repeated);
    }
    let granted = granted_to(tx, &task.space)?.is_some_and(|granted| &granted != sender);
    if granted || crate::directory::recorded_elsewhere(tx, sender, &task.space)? {
        return Ok(Put::Granted);
    }
    ensure_issues_free(tx, task)?;
    keep(tx, sender, task, now)?;
    Ok(Put::Kept)
}

/// The spaces above `task`'s space, through pooled starts and the spaces
/// machines record alike.
fn line_above(
    tx: &Connection,
    task: &PooledTask,
    entries: &[PoolEntry],
) -> Result<HashSet<SpaceId>> {
    let mut parents: HashMap<SpaceId, Option<SpaceId>> = (entries.iter())
        .map(|entry| (entry.task.space.clone(), entry.task.parent.clone()))
        .collect();
    for listed in crate::directory::listed_spaces(tx)? {
        parents.insert(listed.space.id, listed.space.parent);
    }
    let mut line = HashSet::new();
    let mut above = task.parent.clone();
    while let Some(parent) = above.take() {
        if !line.insert(parent.clone()) {
            break;
        }
        above = parents.get(&parent).cloned().flatten();
    }
    Ok(line)
}

/// Refuse a sole claim of an issue another pooled start works, besides one
/// above `task`'s space, as a machine refuses one its own spaces work. The
/// pool's transaction decides a race between two such starts, as the link's
/// transaction does on a machine.
fn ensure_issues_free(tx: &Connection, task: &PooledTask) -> Result<()> {
    // A CI job works no issue.
    let PooledWork::Start { launch, .. } = &task.work else {
        return Ok(());
    };
    if !launch.claim.is_sole() || task.issues.is_empty() {
        return Ok(());
    }
    let entries = entries(tx)?;
    let line = line_above(tx, task, &entries)?;
    for issue in &task.issues {
        let workers: Vec<String> = (entries.iter())
            .filter(|entry| entry.task.space != task.space && !line.contains(&entry.task.space))
            .filter(|entry| entry.task.issues.contains(issue))
            .map(|entry| format!("pooled space {} {}", entry.task.number, entry.task.name))
            .collect();
        if !workers.is_empty() {
            let message = format!("{issue} is already worked by {}", workers.join(", "));
            return Err(Refusal::new(Reason::IssueWorked, message).into());
        }
    }
    Ok(())
}

/// Keep `task`, which `sender` sends, in the pool from `now`, ungranted,
/// with a receipt of the send.
fn keep(tx: &Write<'_>, sender: &MemberId, task: &PooledTask, now: UnixTime) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_pool(space_id, number, record, task) VALUES (?1,?2,?3,?4)
         ON CONFLICT(space_id) DO UPDATE SET number=excluded.number,
            granted_to=NULL, granted_at=NULL, record=excluded.record, task=excluded.task",
        params![
            task.space,
            task.number,
            Json::<PooledRecord>::new(Pooled { pooled_at: now }),
            kept_messages::column(task)?
        ],
    )?;
    tx.execute(
        "INSERT INTO hub_pool_receipts(space_id, member_id) VALUES (?1,?2)",
        params![task.space, sender],
    )?;
    Ok(())
}

/// Whether `sender` sent the task of `space` before, since it last
/// confirmed a claim of it.
fn sent_before(tx: &Connection, sender: &MemberId, space: &SpaceId) -> Result<bool> {
    shoal_store::exists(
        tx,
        "SELECT 1 FROM hub_pool_receipts WHERE space_id=?1 AND member_id=?2",
        params![space, sender],
    )
}

/// Drop the receipt of what `member` sent of the task of `space`, which it
/// sends no more.
pub(super) fn forget_receipt(tx: &Write<'_>, space: &SpaceId, member: &MemberId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_pool_receipts WHERE space_id=?1 AND member_id=?2",
        params![space, member],
    )?;
    Ok(())
}

/// The machine the task of `space` is granted to; none while it waits
/// ungranted or the pool has none of it.
fn granted_to(tx: &Connection, space: &SpaceId) -> Result<Option<MemberId>> {
    let granted: Option<Option<MemberId>> = tx
        .query_row(
            "SELECT granted_to FROM hub_pool WHERE space_id=?1",
            [space],
            |row| row.get(0),
        )
        .optional()?;
    Ok(granted.flatten())
}

/// Every pooled task, oldest in the pool first. A row another release
/// wrote is left out, as the hub's other kept messages are.
pub(super) fn entries(tx: &Connection) -> Result<Vec<PoolEntry>> {
    read_entries(tx, "", [])
}

/// The pooled tasks whose space no machine has reported yet, which the
/// hub answers for and lists as its own.
pub(super) fn unrecorded(tx: &Connection) -> Result<Vec<PoolEntry>> {
    let listed = (crate::directory::listed_spaces(tx)?.into_iter())
        .map(|listed| listed.space.id)
        .collect();
    Ok(super::decide::unrecorded(entries(tx)?, &listed))
}

/// The spaces whose pooled starts are granted to `machine` and not yet
/// confirmed.
pub(crate) fn granted_spaces(tx: &Connection, machine: &MemberId) -> Result<HashSet<SpaceId>> {
    let granted = granted(tx, machine)?;
    Ok(granted.into_iter().map(|entry| entry.task.space).collect())
}

/// The tasks granted to `machine`, oldest in the pool first.
pub(super) fn granted(tx: &Connection, machine: &MemberId) -> Result<Vec<PoolEntry>> {
    read_entries(tx, "WHERE granted_to=?1", [machine])
}

/// The pooled task of `space`, if the pool has it.
pub(super) fn entry_of(tx: &Connection, space: &SpaceId) -> Result<Option<PoolEntry>> {
    Ok(read_entries(tx, "WHERE space_id=?1", [space])?.pop())
}

fn read_entries<P: rusqlite::Params>(
    tx: &Connection,
    filter: &str,
    params: P,
) -> Result<Vec<PoolEntry>> {
    let mut statement = tx.prepare(&format!(
        "SELECT record, granted_to, granted_at, task, space_id FROM hub_pool {filter}"
    ))?;
    let rows = statement.query_map(params, entry)?;
    let mut entries = Vec::new();
    for row in rows {
        let (space, read) = row?;
        match read {
            Ok(entry) => entries.push((entry.pooled_at, space, entry)),
            Err(error) => log!("hub: left out the pooled task of space {space}: {error:#}"),
        }
    }
    Ok(oldest_first(entries))
}

/// The items of `pooled` by when they entered the pool, then by space ID.
fn oldest_first<T>(mut pooled: Vec<(UnixTime, SpaceId, T)>) -> Vec<T> {
    pooled.sort_by(|(a_at, a, _), (b_at, b, _)| (a_at, a).cmp(&(b_at, b)));
    pooled.into_iter().map(|(.., item)| item).collect()
}

type ReadEntry = (SpaceId, Result<PoolEntry>);

fn entry(row: &Row<'_>) -> rusqlite::Result<ReadEntry> {
    let pooled_at = row.get::<_, Json<PooledRecord>>(0)?.into_inner().pooled_at;
    let granted_to: Option<MemberId> = row.get(1)?;
    let granted_at: Option<UnixTime> = row.get(2)?;
    let kept: Json<KeptMessage> = row.get(3)?;
    let read = kept_messages::read::<PooledTask>(kept).map(|task| PoolEntry {
        task,
        pooled_at,
        grant: granted_to
            .zip(granted_at)
            .map(|(machine, at)| Grant { machine, at }),
    });
    Ok((row.get(4)?, read))
}

/// Grant `machine` the task of `space`, which only an ungranted task
/// takes, returning the task; none where it took no grant. One already
/// granted to `machine` comes back again, as after a lost answer.
pub(super) fn claim(
    tx: &Write<'_>,
    space: &SpaceId,
    machine: &MemberId,
    now: UnixTime,
) -> Result<Option<PooledTask>> {
    let claimed: Option<Json<KeptMessage>> = tx
        .query_row(
            "UPDATE hub_pool SET granted_to=?2, granted_at=COALESCE(granted_at, ?3)
             WHERE space_id=?1 AND (granted_to IS NULL OR granted_to=?2)
             RETURNING task",
            params![space, machine, now],
            |row| row.get(0),
        )
        .optional()?;
    if claimed.is_some() {
        // The space follows its claimer from the grant on: the claimer's
        // first report, which may come before its confirmation, is no
        // conflicting copy.
        crate::directory::claim_space(tx, machine, space)?;
    }
    claimed.map(kept_messages::read).transpose()
}

/// Keep the CI job `task` in the pool from `now`, ungranted. No machine
/// sends a job as its caller, so it keeps no receipt.
pub(super) fn keep_job(tx: &Write<'_>, task: &PooledTask, now: UnixTime) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_pool(space_id, number, record, task) VALUES (?1,?2,?3,?4)",
        params![
            task.space,
            task.number,
            Json::<PooledRecord>::new(Pooled { pooled_at: now }),
            kept_messages::column(task)?
        ],
    )?;
    Ok(())
}

/// Withdraw the grant of the task of `space` from `machine`, returning
/// whether `machine` held it.
pub(super) fn ungrant(tx: &Write<'_>, space: &SpaceId, machine: &MemberId) -> Result<bool> {
    let changed = tx.execute(
        "UPDATE hub_pool SET granted_to=NULL, granted_at=NULL
         WHERE space_id=?1 AND granted_to=?2",
        params![space, machine],
    )?;
    Ok(changed > 0)
}

/// Drop the task of `space` granted to `machine`. Where it `recorded` the
/// space, keep its number and claim for `machine` from this revision until
/// it lists the space, so no other space takes it meanwhile; a refused
/// start recorded nothing to keep a number for.
/// A CI job stays in the pool while the forge lists it, as
/// [`super::jobs::confirm`] settles it.
pub(super) fn confirm(
    tx: &Write<'_>,
    space: &SpaceId,
    machine: &MemberId,
    recorded: bool,
) -> Result<()> {
    if let Some(job) = super::jobs::records::of_space(tx, space)? {
        return super::jobs::confirm(tx, job, machine, recorded);
    }
    let number: Option<SpaceNumber> = tx
        .query_row(
            "DELETE FROM hub_pool WHERE space_id=?1 AND granted_to=?2 RETURNING number",
            params![space, machine],
            |row| row.get(0),
        )
        .optional()?;
    match number {
        Some(number) if recorded => {
            crate::directory::keep_number_for_claim(tx, machine, space, number)?;
        }
        // A refused start leaves the space its grant claimed to no one.
        Some(_) => crate::directory::release_space_claim(tx, machine, space)?,
        None => {}
    }
    // A claimer that sent the start itself, as its caller, sends it no more.
    tx.execute(
        "DELETE FROM hub_pool_receipts WHERE space_id=?1 AND member_id=?2",
        params![space, machine],
    )?;
    Ok(())
}

/// What a change to a pooled task found.
#[derive(Debug)]
pub(crate) enum Found {
    /// The pool has no task of the space.
    Absent,
    /// The task waited ungranted, as the change left it.
    Waiting(Box<PooledTask>),
    /// The task is granted to this machine, which keeps it as it was.
    Granted(MemberId),
}

/// Take the ungranted task of `space` out of the pool.
pub(super) fn take(tx: &Write<'_>, space: &SpaceId) -> Result<Found> {
    change(tx, space, |_| None)
}

/// Replace the ungranted task of `space` with what `change` makes of it,
/// or take it out of the pool where that is none.
pub(super) fn change(
    tx: &Write<'_>,
    space: &SpaceId,
    change: impl FnOnce(PooledTask) -> Option<PooledTask>,
) -> Result<Found> {
    let Some(entry) = entry_of(tx, space)? else {
        return Ok(Found::Absent);
    };
    if let Some(grant) = entry.grant {
        return Ok(Found::Granted(grant.machine));
    }
    let Some(task) = change(entry.task.clone()) else {
        tx.execute("DELETE FROM hub_pool WHERE space_id=?1", [space])?;
        return Ok(Found::Waiting(Box::new(entry.task)));
    };
    tx.execute(
        "UPDATE hub_pool SET task=?2 WHERE space_id=?1",
        params![space, kept_messages::column(&task)?],
    )?;
    Ok(Found::Waiting(Box::new(task)))
}

/// Withdraw the grant of the task of `space` to `machine`, which never
/// recorded it, so it waits ungranted again.
pub(super) fn withdraw(tx: &Write<'_>, space: &SpaceId, machine: &MemberId) -> Result<()> {
    let withdrawn = tx.execute(
        "UPDATE hub_pool SET granted_to=NULL, granted_at=NULL WHERE space_id=?1 AND granted_to=?2",
        params![space, machine],
    )?;
    if withdrawn > 0 {
        crate::directory::release_space_claim(tx, machine, space)?;
    }
    Ok(())
}

/// Withdraw the grants of `member`, which left the hub or was revoked and
/// records none of their spaces from now on, and the run links its reports
/// gave. A CI job waits again as one its claimer gives back does, with the
/// run links reports gave meanwhile.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    super::jobs::forget_links(tx, member)?;
    for entry in granted(tx, member)? {
        if entry.task.job().is_some() {
            super::jobs::unclaim(tx, member, &entry.task.space)?;
        }
    }
    tx.execute(
        "UPDATE hub_pool SET granted_to=NULL, granted_at=NULL WHERE granted_to=?1",
        [member],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
