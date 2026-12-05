//! The hub's one sequence of alert numbers across its machines, which gives
//! a number again only once its quiet period after it was freed ends.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::alerts::{AlertNumbering, AlertRenumbering, AlertsReport};

use crate::{held_back, time::UnixTime};

/// How many spare alert numbers the hub keeps for each machine.
const SPARES: usize = 20;

/// Take `member`'s `report` of its alert numbers as of `now`. Takes or
/// renumbers each number it took on its own and each its unread alerts
/// hold, and frees the spares it used or never heard of. Returns the numbers
/// kept for the machine, with its spares topped up.
pub(crate) fn number(
    tx: &Write<'_>,
    member: &MemberId,
    report: &AlertsReport,
    now: UnixTime,
) -> Result<AlertNumbering> {
    forget_quiet_periods(tx, now)?;
    let mut settled = Settled::default();
    // Confirmed first, so no new number takes one confirmed.
    settled.confirm(tx, member, &report.unconfirmed)?;
    settled.hold(tx, member, &report.held)?;
    let renumbered = settled.renumber(tx, member)?;
    let left: HashSet<i64> = report.spares.iter().copied().collect();
    free_unneeded(tx, member, &left, &settled.kept, now)?;
    Ok(AlertNumbering {
        spares: topped_up_spares(tx, member)?,
        confirmed: settled.confirmed,
        renumbered,
        ..AlertNumbering::default()
    })
}

/// What a report's numbers settle into: those the machine keeps, those
/// confirmed among them, and those another machine or a quiet period
/// holds, which take new numbers.
#[derive(Default)]
struct Settled {
    kept: HashSet<i64>,
    confirmed: Vec<i64>,
    taken: Vec<i64>,
}

impl Settled {
    /// Confirm each of the `unconfirmed` numbers `member`'s alerts took that
    /// the hub keeps for it or that is free; the others are taken.
    fn confirm(&mut self, tx: &Write<'_>, member: &MemberId, unconfirmed: &[i64]) -> Result<()> {
        for number in sorted(unconfirmed) {
            if keeps(tx, member, number)? || is_free(tx, number)? {
                keep(tx, member, number, false)?;
                self.confirmed.push(number);
                self.kept.insert(number);
            } else {
                self.taken.push(number);
            }
        }
        Ok(())
    }

    /// Keep for `member` each number its unread alerts hold that no other
    /// machine holds, as one a quiet period took from it by mistake; the
    /// others are taken.
    fn hold(&mut self, tx: &Write<'_>, member: &MemberId, held: &[i64]) -> Result<()> {
        for number in sorted(held) {
            if held_by_another(tx, member, number)? {
                self.taken.push(number);
            } else {
                keep(tx, member, number, false)?;
                self.kept.insert(number);
            }
        }
        Ok(())
    }

    /// Give each taken number's alert the smallest number free, which the
    /// hub keeps for `member`.
    fn renumber(&mut self, tx: &Write<'_>, member: &MemberId) -> Result<Vec<AlertRenumbering>> {
        let mut renumbered = Vec::new();
        for from in std::mem::take(&mut self.taken) {
            let to = smallest_free(tx)?;
            keep(tx, member, to, false)?;
            renumbered.push(AlertRenumbering { from, to });
            self.kept.insert(to);
        }
        Ok(renumbered)
    }
}

/// The spares the hub keeps for `member`, topped up to [`SPARES`] with the
/// smallest numbers free.
fn topped_up_spares(tx: &Write<'_>, member: &MemberId) -> Result<Vec<i64>> {
    let mut spares = spares(tx, member)?;
    while spares.len() < SPARES {
        let spare = smallest_free(tx)?;
        keep(tx, member, spare, true)?;
        spares.push(spare);
    }
    Ok(spares)
}

/// Free every number the hub keeps for `member` as of `now`, as once it
/// revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId, now: UnixTime) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO hub_freed_alert_numbers(number, freed_at)
            SELECT number, ?2 FROM hub_alert_numbers WHERE member_id=?1",
        params![member, now],
    )?;
    tx.execute("DELETE FROM hub_alert_numbers WHERE member_id=?1", [member])?;
    Ok(())
}

fn sorted(numbers: &[i64]) -> Vec<i64> {
    let mut numbers = numbers.to_vec();
    numbers.sort_unstable();
    numbers.dedup();
    numbers
}

/// Forget the numbers whose quiet period ended by `now`, which are free.
fn forget_quiet_periods(tx: &Write<'_>, now: UnixTime) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_freed_alert_numbers WHERE freed_at < ?1",
        [held_back::quiet_since(now)],
    )?;
    Ok(())
}

/// Whether no machine holds `number` and no quiet period holds it back.
fn is_free(db: &Connection, number: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM hub_alert_numbers WHERE number=?1)
            AND NOT EXISTS(SELECT 1 FROM hub_freed_alert_numbers WHERE number=?1)",
        [number],
        |row| row.get(0),
    )?)
}

/// The smallest number no machine holds and no quiet period holds back.
fn smallest_free(db: &Connection) -> Result<i64> {
    let held = db
        .prepare(
            "SELECT number FROM hub_alert_numbers
            UNION ALL SELECT number FROM hub_freed_alert_numbers",
        )?
        .query_map([], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let held = held
        .into_iter()
        .filter_map(|number| u64::try_from(number).ok());
    Ok(i64::try_from(shoal_ids::numbers::smallest_free(held))?)
}

/// Whether the hub keeps `number` for `member`, as a spare or for an
/// alert of its own.
fn keeps(db: &Connection, member: &MemberId, number: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_alert_numbers WHERE number=?1 AND member_id=?2)",
        params![number, member],
        |row| row.get(0),
    )?)
}

/// Whether the hub keeps `number` for a machine other than `member`.
fn held_by_another(db: &Connection, member: &MemberId, number: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_alert_numbers WHERE number=?1 AND member_id<>?2)",
        params![number, member],
        |row| row.get(0),
    )?)
}

/// Keep `number` for `member`: as a spare, or for one of its alerts. A
/// number it keeps no longer waits out a quiet period.
fn keep(tx: &Write<'_>, member: &MemberId, number: i64, spare: bool) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_alert_numbers(number, member_id, spare) VALUES (?1,?2,?3)
         ON CONFLICT(number) DO UPDATE SET spare=excluded.spare",
        params![number, member, spare],
    )?;
    tx.execute(
        "DELETE FROM hub_freed_alert_numbers WHERE number=?1",
        [number],
    )?;
    Ok(())
}

/// Free, as of `now`, what the hub keeps for `member` and no longer needs:
/// the spares the machine does not report as `left`, and the numbers of
/// its alerts that it no longer reports. Numbers it `kept` now stay.
fn free_unneeded(
    tx: &Write<'_>,
    member: &MemberId,
    left: &HashSet<i64>,
    kept: &HashSet<i64>,
    now: UnixTime,
) -> Result<()> {
    let mut statement =
        tx.prepare("SELECT number, spare FROM hub_alert_numbers WHERE member_id=?1")?;
    let rows = statement.query_map([member], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let held: Vec<(i64, bool)> = rows.collect::<rusqlite::Result<_>>()?;
    for (number, spare) in held {
        let needed = match spare {
            true => left.contains(&number),
            false => kept.contains(&number),
        };
        if !needed {
            free(tx, number, now)?;
        }
    }
    Ok(())
}

/// Free `number` at `now`, which starts its quiet period.
fn free(tx: &Write<'_>, number: i64, now: UnixTime) -> Result<()> {
    tx.execute("DELETE FROM hub_alert_numbers WHERE number=?1", [number])?;
    tx.execute(
        "INSERT OR REPLACE INTO hub_freed_alert_numbers(number, freed_at) VALUES (?1,?2)",
        params![number, now],
    )?;
    Ok(())
}

fn spares(db: &Connection, member: &MemberId) -> Result<Vec<i64>> {
    let mut statement = db.prepare(
        "SELECT number FROM hub_alert_numbers WHERE member_id=?1 AND spare=1 ORDER BY number",
    )?;
    let numbers = statement.query_map([member], |row| row.get(0))?;
    Ok(numbers.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
