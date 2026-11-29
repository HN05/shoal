//! The hub's record of the machines that went dark, as by an announced
//! sleep or shutdown, kept in its store so a restart of the hub's daemon
//! changes nothing.
use rusqlite::Connection;
use shoal_store::Write;
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};

use anyhow::Result;
use rusqlite::params;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::{
    availability::Availability,
    dark::{Lagging, Power},
    directory::Directory,
};
use tokio::sync::Notify;

use crate::{Hub, daemon::Daemon, log, time::UnixTime};

/// What the hub keeps in memory of the machines that may go dark.
#[derive(Default)]
pub(crate) struct DarkMachines {
    /// How each machine with a battery was powered as it last reported,
    /// and when.
    powers: Mutex<HashMap<MemberId, (Power, UnixTime)>>,
    /// Wakes the look for spaces to take over, as once the hub holds an
    /// update for a machine that went dark.
    look: Notify,
    /// The spaces of each dark machine whose takeover the hub tried,
    /// which it does not try again before that machine's link opens.
    tried: Mutex<HashMap<MemberId, HashSet<SpaceId>>>,
}

impl DarkMachines {
    /// Keep how `member` is powered as it reports now, none without a
    /// battery.
    pub(crate) fn powered(&self, member: &MemberId, power: Option<Power>) {
        let mut powers = self.powers.lock().unwrap();
        match power {
            Some(power) => drop(powers.insert(member.clone(), (power, UnixTime::now()))),
            None => drop(powers.remove(member)),
        }
    }

    /// When `member` last reported, while that report said its battery was
    /// nearly empty.
    fn ran_out_at(&self, member: &MemberId) -> Option<UnixTime> {
        let powers = self.powers.lock().unwrap();
        (powers.get(member))
            .filter(|(power, _)| power.nearly_empty())
            .map(|(_, at)| *at)
    }

    /// Look for spaces to take over now.
    pub(crate) fn look(&self) {
        self.look.notify_one();
    }
}

impl Hub {
    /// As the hub: take `member`'s notice that it goes dark now, with the
    /// spaces whose packages lack changes, in place of any record of it
    /// going dark before.
    pub(crate) async fn hear_going_dark(
        &self,
        member: &MemberId,
        lagging: Vec<Lagging>,
    ) -> Result<()> {
        let member = member.clone();
        let now = UnixTime::now();
        (self.store)
            .write(move |tx| record(tx, &member, now, &lagging))
            .await?;
        self.dark.look();
        Ok(())
    }

    /// As the hub: forget that `member` went dark, once its link opened or
    /// it said it stays.
    pub(crate) async fn hear_back(&self, member: &MemberId) {
        self.dark.tried.lock().unwrap().remove(member);
        let id = member.clone();
        if let Err(error) = self.store.write(move |tx| forget(tx, &id)).await {
            log!("hub: could not forget that machine {member} went dark: {error:#}");
        }
    }

    /// As the hub: count the drop of `member`'s link as going dark at its
    /// last report, when that report said its battery was nearly empty,
    /// unless it went dark already. A machine that went dark may be due
    /// for its takeover once its link is down.
    pub(crate) async fn hear_drop(&self, daemon: &dyn Daemon, member: &MemberId) {
        let Some(at) = self.dark.ran_out_at(member) else {
            return self.dark.look();
        };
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
                log!("hub: could not record that machine {member} ran out of battery: {error:#}")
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
/// `lagging` says, in place of any record of it going dark before.
fn record(tx: &Write<'_>, member: &MemberId, at: UnixTime, lagging: &[Lagging]) -> Result<()> {
    tx.execute(
        "UPDATE hub_members SET dark_at=?2 WHERE id=?1",
        params![member, at],
    )?;
    tx.execute("DELETE FROM hub_dark_lags WHERE member_id=?1", [member])?;
    let mut insert = tx.prepare(
        "INSERT INTO hub_dark_lags(space_id, member_id, since) VALUES (?1,?2,?3)
         ON CONFLICT(space_id) DO UPDATE SET member_id=excluded.member_id, since=excluded.since",
    )?;
    for lag in lagging {
        insert.execute(params![lag.space, member, lag.since])?;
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
    let dark: Option<UnixTime> = tx.query_row(
        "SELECT dark_at FROM hub_members WHERE id=?1",
        [member],
        |row| row.get(0),
    )?;
    match dark {
        Some(_) => Ok(()),
        None => record(tx, member, at, lagging),
    }
}

pub(super) fn dark_members(tx: &Connection) -> Result<HashSet<MemberId>> {
    let mut statement = tx.prepare("SELECT id FROM hub_members WHERE dark_at IS NOT NULL")?;
    let ids = statement.query_map([], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// Forget that `member` went dark, as once its link opened or the hub
/// revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute("UPDATE hub_members SET dark_at=NULL WHERE id=?1", [member])?;
    tx.execute("DELETE FROM hub_dark_lags WHERE member_id=?1", [member])?;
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
    tx.execute(
        "DELETE FROM hub_dark_lags WHERE space_id=?1 AND member_id=?2
            AND ?3 >= (SELECT dark_at FROM hub_members WHERE id=?2)",
        params![id, member, arrived_at],
    )?;
    Ok(())
}

mod taking_over;
#[cfg(test)]
mod tests;
