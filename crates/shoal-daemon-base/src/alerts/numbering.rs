//! How this machine numbers its alerts in a hub's one sequence of alert
//! numbers, as `docs/design/hub.md` describes. A machine in no hub leaves
//! the numbers to the store.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::{Key, State, Write};

use super::{deliveries, places, receipts, record, sharing};
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What this machine keeps of the hub's sequence while it takes part
    /// in one.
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
    /// A number an alert here took that waits for the hub to confirm it.
    pub(crate) UnconfirmedKind(Unconfirmed) kind hub_unconfirmed_alerts {
        fn key(unconfirmed: &Unconfirmed) -> Key {
            Key::new(unconfirmed.number.to_string())
        }
    }
    schema = crate::SCHEMA;
    writer = UnconfirmedWriter;
    samples = tests::unconfirmed();
}

/// The key of the one record of [`NumberingKind`].
const HUB: &str = "hub";

/// The highest number an alert here took, the highest another machine's
/// alert took that this machine saw, and the spares the hub gave this
/// machine for new alerts, in order.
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

/// The number a new alert takes from the hub's sequence; none while this
/// machine takes no part in one, where the store numbers it.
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

/// Remember that another machine's alert took `number`, which a number
/// this machine takes above its spares then passes.
pub fn saw(tx: &Write<'_>, number: i64) {
    raise(tx, |numbering| numbering.seen = numbering.seen.max(number));
}

/// Delete the alert numbered `number` that needs its number no more and was
/// recorded before `before`, as once the hub gives that number again. An
/// alert recorded
/// since took the number after the hub gave it, so it stays.
pub fn displace(tx: &Write<'_>, number: i64, before: UnixTime) {
    let state = tx.state();
    let displaced = record::get(&state, number)
        .is_some_and(|kept| !sharing::holds_number(&state, kept) && kept.created_at < before);
    if displaced {
        record::delete(tx, [number]);
    }
}

/// Give the alert `from` the number `to`, with its receipts and the
/// deliveries it stands for, unless an alert here holds `to` already; whether it did.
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

/// Keep `spares`, the numbers the hub gives this machine, as those new
/// alerts take, in place of any kept before. Once the hub first numbers
/// this machine's alerts, the highest number taken starts at the highest
/// the store gave, withdrawn or not.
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

/// The highest number the store gave an alert here, withdrawn or not, as
/// it numbers alerts before the hub does.
pub fn store_numbered(state: &State) -> i64 {
    places::highest(state)
}

/// Have the alert numbered `number` wait for the hub to confirm its number.
pub fn await_confirmation(tx: &Write<'_>, number: i64) {
    tx.put(&UnconfirmedWriter::new(), Unconfirmed { number });
}

/// Record that the hub confirmed `number`, which then waits no more.
pub fn confirm(tx: &Write<'_>, number: i64) {
    tx.remove(&UnconfirmedWriter::new(), &Key::new(number.to_string()));
}

/// Stop numbering from a hub's sequence, as once this machine neither
/// takes the hub role nor is a member of a hub.
pub fn forget(tx: &Write<'_>) {
    tx.remove(&NumberingWriter::new(), &Key::new(HUB));
    for number in unconfirmed(&tx.state()) {
        confirm(tx, number);
    }
}

/// Number this machine's alerts from the hub's sequence, with `taken`,
/// `seen` and `spares`, as the tests of the hub's side seed it.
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

/// Whether the hub numbers this machine's alerts.
pub fn numbered_by_hub(state: &State) -> bool {
    numbering(state).is_some()
}

pub fn spare_pool(state: &State) -> Option<&[i64]> {
    numbering(state).map(|pool| pool.spares.as_slice())
}

/// The spares the hub gave this machine that no alert took, in order.
pub fn spares(state: &State) -> Vec<i64> {
    spare_pool(state).unwrap_or_default().to_vec()
}

/// The numbers alerts here took that wait for the hub to confirm them, in
/// order.
pub fn unconfirmed(state: &State) -> Vec<i64> {
    let mut numbers: Vec<i64> = (state.all::<UnconfirmedKind>())
        .map(|unconfirmed| unconfirmed.number)
        .collect();
    numbers.sort_unstable();
    numbers
}

/// Remember that an alert here took `number`. The highest number taken
/// only grows, so a number taken above it while the hub cannot be reached
/// passes every one taken before, however low the spares since.
fn took(tx: &Write<'_>, number: i64) {
    raise(tx, |numbering| {
        numbering.taken = numbering.taken.max(number)
    });
}

/// Apply `change` to what this machine keeps of the hub's sequence, while
/// it keeps it.
fn raise(tx: &Write<'_>, change: impl FnOnce(&mut Numbering)) {
    let Some(mut numbering) = numbering(&tx.state()).cloned() else {
        return;
    };
    change(&mut numbering);
    tx.put(&NumberingWriter::new(), numbering);
}

/// What this machine keeps of the hub's sequence, none while it takes no
/// part in one.
fn numbering(state: &State) -> Option<&Numbering> {
    state.get::<NumberingKind>(&Key::new(HUB))
}

/// The smallest spare that no alert here holds, as one recorded before the
/// hub numbered this machine's alerts.
fn free_spare(state: &State, numbering: &Numbering) -> Option<i64> {
    (numbering.spares.iter().copied()).find(|spare| record::get(state, *spare).is_none())
}

/// The number above every one this machine took, holds, keeps as a spare
/// or saw another machine's alert take.
fn above_known(state: &State, numbering: &Numbering) -> i64 {
    let held = (record::records(state).iter()).map(|kept| kept.id).max();
    let spare = numbering.spares.iter().copied().max();
    let known = [Some(numbering.taken), Some(numbering.seen), held, spare];
    known.into_iter().flatten().max().unwrap_or(0) + 1
}

#[cfg(test)]
mod tests;
