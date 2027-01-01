use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::{Key, State, Write};

use super::{deliveries, places, receipts, record, sharing};
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) NumberingKind(Numbering) kind hub_alert_numbering {
        fn key(_: &Numbering) -> Key {
            Key::new(HUB)
        }
    }
    schema = crate::SCHEMA;
    writer = NumberingWriter;
    samples = tests::numberings();
}

shoal_store::stored_record! {
    pub(crate) UnconfirmedKind(Unconfirmed) kind hub_unconfirmed_alerts {
        fn key(unconfirmed: &Unconfirmed) -> Key {
            Key::new(unconfirmed.number.to_string())
        }
    }
    schema = crate::SCHEMA;
    writer = UnconfirmedWriter;
    samples = tests::unconfirmed();
}

const HUB: &str = "hub";

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Numbering {
    taken: i64,
    seen: i64,
    spares: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Unconfirmed {
    number: i64,
}

pub fn next(tx: &Write<'_>) -> Result<Option<i64>> {
    let Some(mut numbering) = numbering(&tx.state()).cloned() else {
        return Ok(None);
    };
    let number = match free_spare(&tx.state(), &numbering) {
        Some(spare) => {
            // Taken out of the spares, so a withdrawal before the next
            // report leaves it to no other alert soon after.
            numbering.spares.retain(|kept| *kept != spare);
            spare
        }
        None => {
            let above = above_known(&tx.state(), &numbering);
            await_confirmation(tx, above);
            above
        }
    };
    numbering.taken = numbering.taken.max(number);
    tx.put(&NumberingWriter::new(), numbering);
    Ok(Some(number))
}

pub fn saw(tx: &Write<'_>, number: i64) {
    raise(tx, |numbering| numbering.seen = numbering.seen.max(number));
}

/// An alert recorded since `before` took the number after the hub gave it
/// again, so it stays.
pub fn displace(tx: &Write<'_>, number: i64, before: UnixTime) {
    let state = tx.state();
    let displaced = record::get(&state, number)
        .is_some_and(|kept| !sharing::holds_number(&state, kept) && kept.created_at < before);
    if displaced {
        record::delete(tx, [number]);
    }
}

pub fn renumber(tx: &Write<'_>, from: i64, to: i64) -> bool {
    let state = tx.state();
    if record::get(&state, to).is_some() {
        return false;
    }
    let Some(mut kept) = record::get(&state, from).cloned() else {
        return false;
    };
    kept.id = to;
    record::put(tx, kept);
    receipts::renumber(tx, from, to);
    deliveries::renumber(tx, from, to);
    record::delete(tx, [from]);
    took(tx, to);
    true
}

pub fn keep_spares(tx: &Write<'_>, spares: &[i64]) {
    let state = tx.state();
    let mut numbering = numbering(&state).cloned().unwrap_or_else(|| Numbering {
        taken: store_numbered(&state),
        ..Numbering::default()
    });
    numbering.spares = spares.to_vec();
    numbering.spares.sort_unstable();
    numbering.spares.dedup();
    tx.put(&NumberingWriter::new(), numbering);
}

pub fn store_numbered(state: &State) -> i64 {
    places::highest(state)
}

pub fn await_confirmation(tx: &Write<'_>, number: i64) {
    tx.put(&UnconfirmedWriter::new(), Unconfirmed { number });
}

pub fn confirm(tx: &Write<'_>, number: i64) {
    tx.remove(&UnconfirmedWriter::new(), &Key::new(number.to_string()));
}

pub fn forget(tx: &Write<'_>) {
    tx.remove(&NumberingWriter::new(), &Key::new(HUB));
    for number in unconfirmed(&tx.state()) {
        confirm(tx, number);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn seed(tx: &Write<'_>, taken: i64, seen: i64, spares: &[i64]) {
    let mut spares = spares.to_vec();
    spares.sort_unstable();
    let numbering = Numbering {
        taken,
        seen,
        spares,
    };
    tx.put(&NumberingWriter::new(), numbering);
}

pub fn numbered_by_hub(state: &State) -> bool {
    numbering(state).is_some()
}

pub fn spare_pool(state: &State) -> Option<&[i64]> {
    numbering(state).map(|pool| pool.spares.as_slice())
}

pub fn spares(state: &State) -> Vec<i64> {
    spare_pool(state).unwrap_or_default().to_vec()
}

pub fn unconfirmed(state: &State) -> Vec<i64> {
    let mut numbers: Vec<i64> = (state.all::<UnconfirmedKind>())
        .map(|unconfirmed| unconfirmed.number)
        .collect();
    numbers.sort_unstable();
    numbers
}

/// The highest number only grows, so one taken while the hub cannot be reached
/// passes every one taken before, however low the spares since.
fn took(tx: &Write<'_>, number: i64) {
    raise(tx, |numbering| {
        numbering.taken = numbering.taken.max(number)
    });
}

fn raise(tx: &Write<'_>, change: impl FnOnce(&mut Numbering)) {
    let Some(mut numbering) = numbering(&tx.state()).cloned() else {
        return;
    };
    change(&mut numbering);
    tx.put(&NumberingWriter::new(), numbering);
}

fn numbering(state: &State) -> Option<&Numbering> {
    state.get::<NumberingKind>(&Key::new(HUB))
}

fn free_spare(state: &State, numbering: &Numbering) -> Option<i64> {
    (numbering.spares.iter().copied()).find(|spare| record::get(state, *spare).is_none())
}

fn above_known(state: &State, numbering: &Numbering) -> i64 {
    let held = (record::records(state).iter()).map(|kept| kept.id).max();
    let spare = numbering.spares.iter().copied().max();
    let known = [Some(numbering.taken), Some(numbering.seen), held, spare];
    known.into_iter().flatten().max().unwrap_or(0) + 1
}

#[cfg(test)]
mod tests;
