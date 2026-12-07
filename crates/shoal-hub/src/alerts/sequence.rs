//! The hub's one sequence of alert numbers across its machines, which gives
//! a number again only once its quiet period after it was freed ends.
use std::collections::HashSet;

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::alerts::{AlertNumbering, AlertRenumbering, AlertsReport};
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use crate::{held_back, time::UnixTime};

shoal_store::stored_record! {
    /// An alert number the hub keeps for a machine: as a spare, or for one
    /// of its alerts.
    pub(crate) KeptNumberKind(KeptAlertNumber) kind hub_alert_numbers {
        const INDEXES: &'static [Index<KeptAlertNumber>] = &[BY_MEMBER];

        fn key(kept: &KeptAlertNumber) -> Key {
            Key::new(kept.number.to_string())
        }
    }
    schema = crate::SCHEMA;
    writer = KeptNumberWriter;
    samples = tests::kept_numbers();
}

shoal_store::stored_record! {
    /// An alert number freed at a time, which no machine takes until its
    /// quiet period ends.
    pub(crate) FreedNumberKind(FreedAlertNumber) kind hub_freed_alert_numbers {
        fn key(freed: &FreedAlertNumber) -> Key {
            Key::new(freed.number.to_string())
        }
    }
    schema = crate::SCHEMA;
    writer = FreedNumberWriter;
    samples = tests::freed_numbers();
}

/// The numbers the hub keeps for each machine.
const BY_MEMBER: Index<KeptAlertNumber> = Index {
    name: "by_member",
    key: |kept| Some(Key::new(kept.member_id.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct KeptAlertNumber {
    number: i64,
    member_id: MemberId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    spare: bool,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct FreedAlertNumber {
    number: i64,
    freed_at: UnixTime,
}

fn number_key(number: i64) -> Key {
    Key::new(number.to_string())
}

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
    forget_quiet_periods(tx, now);
    let mut settled = Settled::default();
    // Confirmed first, so no new number takes one confirmed.
    settled.confirm(tx, member, &report.unconfirmed)?;
    settled.hold(tx, member, &report.held)?;
    let renumbered = settled.renumber(tx, member)?;
    let left: HashSet<i64> = report.spares.iter().copied().collect();
    free_unneeded(tx, member, &left, &settled.kept, now);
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
            let state = tx.state();
            if keeps(&state, member, number) || is_free(&state, number) {
                keep(tx, member, number, false);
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
            if held_by_another(&tx.state(), member, number) {
                self.taken.push(number);
            } else {
                keep(tx, member, number, false);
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
            let to = smallest_free(&tx.state())?;
            keep(tx, member, to, false);
            renumbered.push(AlertRenumbering { from, to });
            self.kept.insert(to);
        }
        Ok(renumbered)
    }
}

/// The spares the hub keeps for `member`, topped up to [`SPARES`] with the
/// smallest numbers free.
fn topped_up_spares(tx: &Write<'_>, member: &MemberId) -> Result<Vec<i64>> {
    let mut spares = spares(&tx.state(), member);
    while spares.len() < SPARES {
        let spare = smallest_free(&tx.state())?;
        keep(tx, member, spare, true);
        spares.push(spare);
    }
    Ok(spares)
}

/// Free every number the hub keeps for `member` as of `now`, as once it
/// revoked it.
pub(crate) fn forget(tx: &Write<'_>, member: &MemberId, now: UnixTime) {
    for (number, _) in held_by(&tx.state(), member) {
        free(tx, number, now);
    }
}

fn sorted(numbers: &[i64]) -> Vec<i64> {
    let mut numbers = numbers.to_vec();
    numbers.sort_unstable();
    numbers.dedup();
    numbers
}

/// Forget the numbers whose quiet period ended by `now`, which are free.
fn forget_quiet_periods(tx: &Write<'_>, now: UnixTime) {
    let quiet_since = held_back::quiet_since(now);
    let state = tx.state();
    let ended = (state.all::<FreedNumberKind>()).filter(|freed| freed.freed_at < quiet_since);
    for freed in ended {
        tx.remove(&FreedNumberWriter::new(), &number_key(freed.number));
    }
}

/// Whether no machine holds `number` and no quiet period holds it back.
fn is_free(state: &State, number: i64) -> bool {
    let key = number_key(number);
    state.get::<KeptNumberKind>(&key).is_none() && state.get::<FreedNumberKind>(&key).is_none()
}

/// The smallest number no machine holds and no quiet period holds back.
fn smallest_free(state: &State) -> Result<i64> {
    let kept = state.all::<KeptNumberKind>().map(|kept| kept.number);
    let freed = state.all::<FreedNumberKind>().map(|freed| freed.number);
    let held = (kept.chain(freed)).filter_map(|number| u64::try_from(number).ok());
    Ok(i64::try_from(shoal_ids::numbers::smallest_free(held))?)
}

/// Whether the hub keeps `number` for `member`, as a spare or for an
/// alert of its own.
fn keeps(state: &State, member: &MemberId, number: i64) -> bool {
    let kept = state.get::<KeptNumberKind>(&number_key(number));
    kept.is_some_and(|kept| &kept.member_id == member)
}

/// Whether the hub keeps `number` for a machine other than `member`.
fn held_by_another(state: &State, member: &MemberId, number: i64) -> bool {
    let kept = state.get::<KeptNumberKind>(&number_key(number));
    kept.is_some_and(|kept| &kept.member_id != member)
}

/// Keep `number` for `member`: as a spare, or for one of its alerts. A
/// number it keeps no longer waits out a quiet period.
fn keep(tx: &Write<'_>, member: &MemberId, number: i64, spare: bool) {
    let state = tx.state();
    let member_id = match state.get::<KeptNumberKind>(&number_key(number)) {
        Some(kept) => kept.member_id.clone(),
        None => member.clone(),
    };
    let kept = KeptAlertNumber {
        number,
        member_id,
        spare,
    };
    tx.put(&KeptNumberWriter::new(), kept);
    tx.remove(&FreedNumberWriter::new(), &number_key(number));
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
) {
    for (number, spare) in held_by(&tx.state(), member) {
        let needed = match spare {
            true => left.contains(&number),
            false => kept.contains(&number),
        };
        if !needed {
            free(tx, number, now);
        }
    }
}

/// Each number the hub keeps for `member`, with whether it is a spare.
fn held_by(state: &State, member: &MemberId) -> Vec<(i64, bool)> {
    (state.find::<KeptNumberKind>(&BY_MEMBER, &Key::new(member.as_str())))
        .map(|kept| (kept.number, kept.spare))
        .collect()
}

/// Free `number` at `now`, which starts its quiet period.
fn free(tx: &Write<'_>, number: i64, now: UnixTime) {
    tx.remove(&KeptNumberWriter::new(), &number_key(number));
    let freed = FreedAlertNumber {
        number,
        freed_at: now,
    };
    tx.put(&FreedNumberWriter::new(), freed);
}

/// The spares the hub keeps for `member`, smallest first.
fn spares(state: &State, member: &MemberId) -> Vec<i64> {
    let mut spares: Vec<i64> = (held_by(state, member).into_iter())
        .filter_map(|(number, spare)| spare.then_some(number))
        .collect();
    spares.sort_unstable();
    spares
}

#[cfg(test)]
mod tests;
