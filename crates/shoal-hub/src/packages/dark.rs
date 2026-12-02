//! The hub's record of the machines that went dark, as by an announced
//! sleep or shutdown, or a link that dropped while at risk, kept in its
//! store so a restart of the hub's daemon changes nothing.
use rusqlite::Connection;
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{availability::Availability, dark::Lagging, directory::Directory};
use shoal_store::records::Json;
use tokio::sync::Notify;

use crate::{Hub, daemon::Daemon, log, members::record, time::UnixTime};

shoal_store::stored_record! {
    /// Since when a dark machine's space had changes its package lacks,
    /// none when that is unknown.
    LagRecord(StoredLag) in hub_dark_lags.record;
    schema = crate::SCHEMA;
    samples = vec![
        StoredLag { since: Some(UnixTime::from_seconds(1_700_000_000)) },
        StoredLag { since: None },
    ];
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredLag {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<UnixTime>,
}

/// What the hub keeps in memory of the machines that went dark.
#[derive(Default)]
pub(crate) struct DarkMachines {
    /// Wakes the look for spaces to take over, as once the hub holds an
    /// update for a machine that went dark.
    look: Notify,
}

impl DarkMachines {
    /// Look for spaces to take over now.
    pub(crate) fn look(&self) {
        self.look.notify_one();
    }
}

impl Hub {
    /// As the hub: take `member`'s notice that it goes dark now, with the
    /// spaces whose packages lack changes and those `busy` before a
    /// shutdown's stop, in place of any record of it going dark before.
    pub(crate) async fn hear_going_dark(
        &self,
        member: &MemberId,
        (lagging, busy): (Vec<Lagging>, Vec<SpaceId>),
    ) -> Result<()> {
        let member = member.clone();
        let now = UnixTime::now();
        // An announced sleep or shutdown starts none of its claims; a link
        // that only dropped may still prepare them.
        (self.store)
            .write(move |tx| {
                record(tx, &member, now, (&lagging, &busy))?;
                crate::pool::return_claims(tx, &member, now)
            })
            .await?;
        self.dark.look();
        Ok(())
    }

    /// As the hub: forget that `member` went dark, once its link opened or
    /// it said it stays.
    pub(crate) async fn hear_back(&self, member: &MemberId) {
        let id = member.clone();
        if let Err(error) = self.store.write(move |tx| forget(tx, &id)).await {
            log!("hub: could not forget that machine {member} went dark: {error:#}");
        }
    }

    /// As the hub: count the drop of `member`'s link as going dark now, when
    /// its last report said it was at risk, unless it went dark already. A
    /// machine that went dark may be due for its takeover once its link is
    /// down.
    pub(crate) async fn hear_drop(&self, daemon: &dyn Daemon, member: &MemberId) {
        if !self.capacities.at_risk(member) {
            return self.dark.look();
        }
        let at = UnixTime::now();
        let recorded = async {
            let directory = self.local_directory(daemon).await?;
            let lagging = reported_lags(&directory, member);
            let member = member.clone();
            (self.store)
                .write(move |tx| record_unless_dark(tx, &member, at, &lagging))
                .await
        };
        match recorded.await {
            Ok(()) => self.dark.look(),
            Err(error) => {
                log!("hub: could not record that machine {member} went dark at risk: {error:#}")
            }
        }
    }
}

/// What the packages of `member`'s spaces lacked as `directory` lists
/// them: since when each space of an intermittent machine had changes its
/// package lacks, and for any other machine, which keeps no packages
/// current, an unknown lag for every space.
fn reported_lags(directory: &Directory, member: &MemberId) -> Vec<Lagging> {
    let intermittent = (directory.machines.iter())
        .find(|machine| &machine.id == member)
        .and_then(|machine| machine.availability)
        .is_some_and(|told| told.availability == Availability::Intermittent);
    (directory.spaces.iter())
        .filter(|listed| &listed.machine == member)
        .filter_map(|listed| {
            let since = listed.space.unsent_since;
            (!intermittent || since.is_some()).then(|| Lagging {
                space: listed.space.id.clone(),
                since: since.filter(|_| intermittent),
            })
        })
        .collect()
}

/// Record that `member` went dark at `at`, its packages lacking what
/// `lagging` says and the `busy` spaces having had something to do, in
/// place of any record of it going dark before.
fn record(
    tx: &Write<'_>,
    member: &MemberId,
    at: UnixTime,
    (lagging, busy): (&[Lagging], &[SpaceId]),
) -> Result<()> {
    record::update(tx, member, |stored| stored.dark_at = Some(at))?;
    write_lags(tx, member, (lagging, busy))
}

/// Keep `lagging` and `busy` as what `member` reported going dark, in
/// place of what it reported before.
fn write_lags(
    tx: &Write<'_>,
    member: &MemberId,
    (lagging, busy): (&[Lagging], &[SpaceId]),
) -> Result<()> {
    tx.execute("DELETE FROM hub_dark_lags WHERE member_id=?1", [member])?;
    tx.execute("DELETE FROM hub_dark_busy WHERE member_id=?1", [member])?;
    let mut insert = tx.prepare(
        "INSERT INTO hub_dark_lags(space_id, member_id, record) VALUES (?1,?2,?3)
         ON CONFLICT(space_id) DO UPDATE SET member_id=excluded.member_id, record=excluded.record",
    )?;
    for lag in lagging {
        let since = Json::<LagRecord>::new(StoredLag { since: lag.since });
        insert.execute(params![lag.space, member, since])?;
    }
    let mut insert = tx.prepare(
        "INSERT INTO hub_dark_busy(space_id, member_id) VALUES (?1,?2)
         ON CONFLICT(space_id) DO UPDATE SET member_id=excluded.member_id",
    )?;
    for id in busy {
        insert.execute(params![id, member])?;
    }
    Ok(())
}

/// Record what [`record`] records, unless `member` went dark already.
fn record_unless_dark(
    tx: &Write<'_>,
    member: &MemberId,
    at: UnixTime,
    lagging: &[Lagging],
) -> Result<()> {
    match dark_at(tx, member)? {
        Some(_) => Ok(()),
        None => record(tx, member, at, (lagging, &[])),
    }
}

/// The spaces of `member` that its shutdown's notice named as having had
/// something to do before the stop, while it is dark.
pub(super) fn busy_of(tx: &Connection, member: &MemberId) -> Result<HashSet<SpaceId>> {
    let mut statement = tx.prepare("SELECT space_id FROM hub_dark_busy WHERE member_id=?1")?;
    let ids = statement.query_map([member], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn dark_members(tx: &Connection) -> Result<HashSet<MemberId>> {
    Ok((dark(record::rows(tx)?).into_iter())
        .map(|dark| dark.member)
        .collect())
}

/// A member that went dark, as the hub records it.
#[derive(Debug, PartialEq, Eq)]
struct Dark {
    member: MemberId,
    dark_at: UnixTime,
    /// How long after it goes dark the hub takes its spaces over, as it
    /// last said.
    takeover_after_minutes: Option<u32>,
}

/// The members of `rows` that are dark.
fn dark(rows: Vec<record::MemberRow>) -> Vec<Dark> {
    (rows.into_iter())
        .filter_map(|row| {
            Some(Dark {
                dark_at: row.stored.dark_at?,
                takeover_after_minutes: row.stored.takeover_after_minutes,
                member: row.id,
            })
        })
        .collect()
}

/// When `member` went dark, none while it is not dark.
pub(crate) fn dark_at(tx: &Connection, member: &MemberId) -> Result<Option<UnixTime>> {
    Ok(record::stored(tx, member)?.and_then(|stored| stored.dark_at))
}

/// Forget that `member` went dark, as once its link opened or the hub
/// revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    record::update(tx, member, |stored| stored.dark_at = None)?;
    forget_lags(tx, member)
}

/// Forget what `member` reported going dark and what the hub tried of its
/// spaces.
fn forget_lags(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute("DELETE FROM hub_dark_lags WHERE member_id=?1", [member])?;
    tx.execute("DELETE FROM hub_dark_busy WHERE member_id=?1", [member])?;
    tx.execute("DELETE FROM hub_dark_tried WHERE member_id=?1", [member])?;
    Ok(())
}

/// Count the package of the space `id` that `member` sent as current when
/// it began to arrive, at `arrived_at`, no earlier than its notice that it
/// goes dark. Both times are by the hub's clock, so a machine whose clock
/// differs still catches up: it builds the packages it sends as it goes
/// dark after the notice.
pub(super) fn caught_up(
    tx: &Write<'_>,
    member: &MemberId,
    id: &SpaceId,
    arrived_at: UnixTime,
) -> Result<()> {
    if catches_up(dark_at(tx, member)?, arrived_at) {
        forget_lag(tx, member, id)?;
    }
    Ok(())
}

/// Forget that `member`'s space `id` lags behind its last package.
fn forget_lag(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_dark_lags WHERE space_id=?1 AND member_id=?2",
        params![id, member],
    )?;
    Ok(())
}

/// Whether a package that began to arrive at `arrived_at` catches its
/// space up for a machine that went dark at `dark_at`, none for one that is
/// not dark.
fn catches_up(dark_at: Option<UnixTime>, arrived_at: UnixTime) -> bool {
    dark_at.is_some_and(|dark_at| arrived_at >= dark_at)
}

mod taking_over;
#[cfg(test)]
mod tests;
