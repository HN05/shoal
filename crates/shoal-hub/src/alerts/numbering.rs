//! This machine's side of the hub's sequence of alert numbers.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_daemon_base::alerts::numbering as numbers_here;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::alerts::{AlertNumbering, AlertRenumbering, AlertsReport};

use crate::{daemon::Records, held_back, time::UnixTime};

/// An unread alert a space sent that took a new number.
pub(crate) struct Renumbered {
    pub(crate) from: i64,
    pub(crate) to: i64,
    pub(crate) sender: SpaceId,
    pub(crate) message: String,
}

/// What this machine reports of its alerts' numbers: the spares it has
/// not used, the numbers the hub has not confirmed, which are every
/// alert's until the hub first numbers this machine's alerts, and the
/// numbers its other unread alerts hold.
pub(crate) fn reported(db: &Connection) -> Result<AlertsReport> {
    if !numbered_by_hub(db)? {
        return Ok(AlertsReport {
            unconfirmed: numbers(db, "SELECT id FROM alerts ORDER BY id")?,
            ..AlertsReport::default()
        });
    }
    let spares = numbers(
        db,
        "SELECT number FROM hub_alert_numbering_spares
            WHERE number NOT IN (SELECT id FROM alerts) ORDER BY number",
    )?;
    let unconfirmed = numbers(
        db,
        "SELECT number FROM hub_unconfirmed_alerts ORDER BY number",
    )?;
    let held = numbers(
        db,
        "SELECT id FROM alerts WHERE read=0
            AND id NOT IN (SELECT number FROM hub_unconfirmed_alerts) ORDER BY id",
    )?;
    Ok(AlertsReport {
        spares,
        unconfirmed,
        held,
        users: None,
    })
}

/// Take `numbering`, the hub's answer to `reported`, as of `now`: keep its
/// spares, drop the numbers it confirmed from those waiting, and give each
/// alert it renumbers its new number, through `records`, which renumbers
/// what names it. An alert recorded since a first report, which the hub did
/// not number yet, waits for the next. Returns the unread alerts spaces sent
/// that took a new number.
pub(crate) fn take(
    tx: &Write<'_>,
    records: &dyn Records,
    reported: &AlertsReport,
    numbering: &AlertNumbering,
    now: UnixTime,
) -> Result<Vec<Renumbered>> {
    let first = !numbered_by_hub(tx)?;
    let given = Given::of(numbering, &taken_here(tx, reported, first)?);
    displace_given(tx, given.numbers(), now)?;
    numbers_here::keep_spares(tx, &given.spares)?;
    if first {
        wait_unreported(tx, reported)?;
    }
    for number in &numbering.confirmed {
        numbers_here::confirm(tx, *number)?;
    }
    let mut told = Vec::new();
    for renumbering in given.renumbered {
        told.extend(renumber(tx, records, renumbering)?);
    }
    Ok(told)
}

/// The numbers the hub's answer gives this machine that no alert here took
/// since the report: the spares, and the new numbers of the alerts it
/// renumbers. A renumbering it leaves out waits for the next report.
struct Given {
    spares: Vec<i64>,
    renumbered: Vec<AlertRenumbering>,
}

impl Given {
    fn of(numbering: &AlertNumbering, taken: &HashSet<i64>) -> Self {
        let free = |number: &i64| !taken.contains(number);
        Self {
            spares: (numbering.spares.iter().copied()).filter(free).collect(),
            renumbered: (numbering.renumbered.iter().copied())
                .filter(|renumbering| free(&renumbering.to))
                .collect(),
        }
    }

    fn numbers(&self) -> impl Iterator<Item = i64> + '_ {
        (self.spares.iter().copied())
            .chain(self.renumbered.iter().map(|renumbering| renumbering.to))
    }
}

fn numbered_by_hub(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_alert_numbering)",
        [],
        |row| row.get(0),
    )?)
}

/// Delete each read alert here that holds one of the numbers the hub
/// `given` this machine again as of `now`. The hub gives a number only
/// once its quiet period ends, so an alert recorded since then has a
/// number given before and stays.
fn displace_given(tx: &Write<'_>, given: impl Iterator<Item = i64>, now: UnixTime) -> Result<()> {
    let before = held_back::quiet_since(now);
    for number in given {
        numbers_here::displace(tx, number, before)?;
    }
    Ok(())
}

/// The numbers alerts here took that the hub's answer to `reported` may
/// still give: the spares the report carried that an alert took since, the
/// numbers alerts took on their own, which the hub has not settled, and,
/// at the `first` answer, those the store gave since the report. An alert
/// withdrawn meanwhile must leave its number to the hub's quiet period.
fn taken_here(tx: &Connection, reported: &AlertsReport, first: bool) -> Result<HashSet<i64>> {
    let left: HashSet<i64> = numbers(tx, "SELECT number FROM hub_alert_numbering_spares")?
        .into_iter()
        .collect();
    let spares = (reported.spares.iter().copied()).filter(|spare| !left.contains(spare));
    let unconfirmed = numbers(tx, "SELECT number FROM hub_unconfirmed_alerts")?;
    let mut taken: HashSet<i64> = spares.chain(unconfirmed).collect();
    if first {
        let carried = reported.unconfirmed.iter().copied().max().unwrap_or(0);
        taken.extend(carried + 1..=numbers_here::store_numbered(tx)?);
    }
    Ok(taken)
}

/// Have the alerts recorded since the first report, which it did not
/// carry, wait for the hub to confirm their numbers.
fn wait_unreported(tx: &Write<'_>, reported: &AlertsReport) -> Result<()> {
    let carried: HashSet<i64> = reported.unconfirmed.iter().copied().collect();
    for number in numbers(tx, "SELECT id FROM alerts")? {
        if !carried.contains(&number) {
            numbers_here::await_confirmation(tx, number)?;
        }
    }
    Ok(())
}

/// Give the alert numbered `from` the number `to`. Nothing changes when the
/// alert is gone, or when an alert here holds `to`, so it waits for another.
/// Returns the alert when a space sent it unread, so its agent hears of it.
fn renumber(
    tx: &Write<'_>,
    records: &dyn Records,
    AlertRenumbering { from, to }: AlertRenumbering,
) -> Result<Option<Renumbered>> {
    let unread_sent = tx
        .query_row(
            "SELECT space_id, message FROM alerts
                WHERE id=?1 AND read=0 AND sender='space' AND space_id IS NOT NULL",
            [from],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let renumbered = records.alerts().renumber_alert(tx, from, to)?;
    if !shoal_daemon_base::alerts::exists(tx, from)? {
        numbers_here::confirm(tx, from)?;
    }
    if !renumbered {
        return Ok(None);
    }
    Ok(unread_sent.map(|(sender, message)| Renumbered {
        from,
        to,
        sender,
        message,
    }))
}

fn numbers(db: &Connection, query: &str) -> Result<Vec<i64>> {
    let mut statement = db.prepare(query)?;
    let numbers = statement.query_map(params![], |row| row.get(0))?;
    Ok(numbers.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
