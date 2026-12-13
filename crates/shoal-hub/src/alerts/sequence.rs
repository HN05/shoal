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
    pub(crate) FreedNumberKind(FreedAlertNumber) kind hub_freed_alert_numbers {
        fn key(freed: &FreedAlertNumber) -> Key {
            Key::new(freed.number.to_string())
        }
    }
    schema = crate::SCHEMA;
    writer = FreedNumberWriter;
    samples = tests::freed_numbers();
}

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

const SPARES: usize = 20;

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

#[derive(Default)]
struct Settled {
    kept: HashSet<i64>,
    confirmed: Vec<i64>,
    taken: Vec<i64>,
}

impl Settled {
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

fn topped_up_spares(tx: &Write<'_>, member: &MemberId) -> Result<Vec<i64>> {
    let mut spares = spares(&tx.state(), member);
    while spares.len() < SPARES {
        let spare = smallest_free(&tx.state())?;
        keep(tx, member, spare, true);
        spares.push(spare);
    }
    Ok(spares)
}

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

fn forget_quiet_periods(tx: &Write<'_>, now: UnixTime) {
    let quiet_since = held_back::quiet_since(now);
    let state = tx.state();
    let ended = (state.all::<FreedNumberKind>()).filter(|freed| freed.freed_at < quiet_since);
    for freed in ended {
        tx.remove(&FreedNumberWriter::new(), &number_key(freed.number));
    }
}

fn is_free(state: &State, number: i64) -> bool {
    let key = number_key(number);
    state.get::<KeptNumberKind>(&key).is_none() && state.get::<FreedNumberKind>(&key).is_none()
}

fn smallest_free(state: &State) -> Result<i64> {
    let kept = state.all::<KeptNumberKind>().map(|kept| kept.number);
    let freed = state.all::<FreedNumberKind>().map(|freed| freed.number);
    let held = (kept.chain(freed)).filter_map(|number| u64::try_from(number).ok());
    Ok(i64::try_from(shoal_ids::numbers::smallest_free(held))?)
}

fn keeps(state: &State, member: &MemberId, number: i64) -> bool {
    let kept = state.get::<KeptNumberKind>(&number_key(number));
    kept.is_some_and(|kept| &kept.member_id == member)
}

fn held_by_another(state: &State, member: &MemberId, number: i64) -> bool {
    let kept = state.get::<KeptNumberKind>(&number_key(number));
    kept.is_some_and(|kept| &kept.member_id != member)
}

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

fn held_by(state: &State, member: &MemberId) -> Vec<(i64, bool)> {
    (state.find::<KeptNumberKind>(&BY_MEMBER, &Key::new(member.as_str())))
        .map(|kept| (kept.number, kept.spare))
        .collect()
}

fn free(tx: &Write<'_>, number: i64, now: UnixTime) {
    tx.remove(&KeptNumberWriter::new(), &number_key(number));
    let freed = FreedAlertNumber {
        number,
        freed_at: now,
    };
    tx.put(&FreedNumberWriter::new(), freed);
}

fn spares(state: &State, member: &MemberId) -> Vec<i64> {
    let mut spares: Vec<i64> = (held_by(state, member).into_iter())
        .filter_map(|(number, spare)| spare.then_some(number))
        .collect();
    spares.sort_unstable();
    spares
}

#[cfg(test)]
mod tests;
