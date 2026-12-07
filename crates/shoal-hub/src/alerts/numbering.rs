//! This machine's side of the hub's sequence of alert numbers.
use shoal_store::Write;
use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::alerts::{self as alerts_here, numbering as numbers_here};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::alerts::Sender;
use shoal_protocol::hub::alerts::{AlertNumbering, AlertRenumbering, AlertsReport};
use shoal_store::State;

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
pub(crate) fn reported(state: &State) -> AlertsReport {
    if !numbers_here::numbered_by_hub(state) {
        return AlertsReport {
            unconfirmed: alert_numbers(state),
            ..AlertsReport::default()
        };
    }
    let spares = (numbers_here::spares(state).into_iter())
        .filter(|spare| !alerts_here::exists(state, *spare))
        .collect();
    let unconfirmed = numbers_here::unconfirmed(state);
    let mut held: Vec<i64> = (alerts_here::every(state).into_iter())
        .filter(|kept| !kept.read && !unconfirmed.contains(&kept.id))
        .map(|kept| kept.id)
        .collect();
    held.sort_unstable();
    AlertsReport {
        spares,
        unconfirmed,
        held,
        users: None,
    }
}

/// The number of every alert here, in order.
fn alert_numbers(state: &State) -> Vec<i64> {
    let mut numbers: Vec<i64> = (alerts_here::every(state).iter())
        .map(|kept| kept.id)
        .collect();
    numbers.sort_unstable();
    numbers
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
    let first = !numbers_here::numbered_by_hub(&tx.state());
    let given = Given::of(numbering, &taken_here(&tx.state(), reported, first));
    displace_given(tx, given.numbers(), now);
    numbers_here::keep_spares(tx, &given.spares);
    if first {
        wait_unreported(tx, reported);
    }
    for number in &numbering.confirmed {
        numbers_here::confirm(tx, *number);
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

/// Delete each read alert here that holds one of the numbers the hub
/// `given` this machine again as of `now`. The hub gives a number only
/// once its quiet period ends, so an alert recorded since then has a
/// number given before and stays.
fn displace_given(tx: &Write<'_>, given: impl Iterator<Item = i64>, now: UnixTime) {
    let before = held_back::quiet_since(now);
    for number in given {
        numbers_here::displace(tx, number, before);
    }
}

/// The numbers alerts here took that the hub's answer to `reported` may
/// still give: the spares the report carried that an alert took since, the
/// numbers alerts took on their own, which the hub has not settled, and,
/// at the `first` answer, those the store gave since the report. An alert
/// withdrawn meanwhile must leave its number to the hub's quiet period.
fn taken_here(state: &State, reported: &AlertsReport, first: bool) -> HashSet<i64> {
    let left: HashSet<i64> = numbers_here::spares(state).into_iter().collect();
    let spares = (reported.spares.iter().copied()).filter(|spare| !left.contains(spare));
    let unconfirmed = numbers_here::unconfirmed(state);
    let mut taken: HashSet<i64> = spares.chain(unconfirmed).collect();
    if first {
        let carried = reported.unconfirmed.iter().copied().max().unwrap_or(0);
        taken.extend(carried + 1..=numbers_here::store_numbered(state));
    }
    taken
}

/// Have the alerts recorded since the first report, which it did not
/// carry, wait for the hub to confirm their numbers.
fn wait_unreported(tx: &Write<'_>, reported: &AlertsReport) {
    let carried: HashSet<i64> = reported.unconfirmed.iter().copied().collect();
    for number in alert_numbers(&tx.state()) {
        if !carried.contains(&number) {
            numbers_here::await_confirmation(tx, number);
        }
    }
}

/// Give the alert numbered `from` the number `to`. Nothing changes when the
/// alert is gone, or when an alert here holds `to`, so it waits for another.
/// Returns the alert when a space sent it unread, so its agent hears of it.
fn renumber(
    tx: &Write<'_>,
    records: &dyn Records,
    AlertRenumbering { from, to }: AlertRenumbering,
) -> Result<Option<Renumbered>> {
    let unread_sent = (alerts_here::get(&tx.state(), from))
        .filter(|kept| !kept.read && kept.sender == Sender::Space)
        .and_then(|kept| Some((kept.space_id.clone()?, kept.message().to_owned())));
    let renumbered = records.alerts().renumber_alert(tx, from, to)?;
    if !alerts_here::exists(&tx.state(), from) {
        numbers_here::confirm(tx, from);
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

#[cfg(test)]
mod tests;
