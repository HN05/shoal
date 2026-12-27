//! An alert to a set of spaces: one alert with one number, which each member
//! takes a receipt of. A machine that keeps other members keeps a copy under
//! the same number for them.
use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use shoal_ids::{delivery_ids::DeliveryId, member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::alerts::{AlertCopy, AlertRecipient};
use shoal_store::{State, Write};

use super::receipts::{self, Receipt};
use super::record::{self, Kept, Placed, Shared};
use super::{NewAlert, deliveries, numbering, places, withdrawn_copies};
use crate::time::UnixTime;

/// Record `alert` without recipients, under the next number, for the members
/// of a set to join at the place it returns. A caller whose set took nothing
/// ends with [`close`].
pub fn open(tx: &Write<'_>, alert: &NewAlert) -> Result<i64> {
    let number = numbering::next(tx)?;
    let (id, seq) = places::next(tx, number);
    record::put(tx, Kept::of(alert, Placed { id, seq }));
    Ok(seq)
}

/// What came of opening a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenedCopy {
    /// The copy is at this place, without recipients yet.
    At(i64),
    /// The delivery came before, and made the alert of this number.
    Kept(i64),
    /// An alert here that still needs its number holds it.
    NumberHeld,
    /// Its sender withdrew it before it came.
    Withdrawn,
}

/// Record `copy`, a copy of `alert`, for this machine's members of its set to
/// join in the caller's transaction. None joins later, so a copy that nobody
/// has unread stays so.
pub fn open_copy(tx: &Write<'_>, alert: &NewAlert, copy: &AlertCopy) -> OpenedCopy {
    let AlertCopy {
        number,
        delivery,
        owner,
    } = copy;
    let number = *number;
    let state = tx.state();
    if withdrawn_copies::is_withdrawn(&state, delivery) {
        return OpenedCopy::Withdrawn;
    }
    if let Some(copy) = copy_of(&state, delivery) {
        return OpenedCopy::Kept(copy.id);
    }
    if let Some(holder) = record::get(&state, number) {
        if holds_number(&state, holder) {
            return OpenedCopy::NumberHeld;
        }
        record::delete(tx, [number]);
    }
    let (id, seq) = places::next(tx, Some(number));
    let shared = Shared::Copy {
        owner: owner.clone(),
        delivery: delivery.clone(),
    };
    record::put(tx, Kept::of(alert, Placed { id, seq }).shared(shared));
    deliveries::record(tx, delivery, id);
    numbering::saw(tx, number);
    OpenedCopy::At(seq)
}

/// The copy this machine keeps of the alert that came by `delivery`.
pub fn copy_of<'s>(state: &'s State, delivery: &DeliveryId) -> Option<&'s Kept> {
    let id = deliveries::alert_of(state, delivery)?;
    record::get(state, id).filter(|kept| kept.is_copy())
}

/// Have the copy that comes by `delivery` reach nobody from now on. Those
/// here who received it keep it until it is taken back from them.
pub fn withdraw_copy(tx: &Write<'_>, delivery: DeliveryId) {
    withdrawn_copies::record(tx, delivery, UnixTime::now());
}

/// Whether `kept` still needs its number: a recipient here has yet to read
/// it, or another machine goes by it.
pub fn holds_number(state: &State, kept: &Kept) -> bool {
    kept.shares_number() || receipts::unread(state, kept.id)
}

/// The copies here that nobody has unread, as their owners do not know yet.
pub fn copies_to_return(state: &State) -> Vec<&Kept> {
    (record::records(state).into_iter())
        .filter(|kept| kept.awaited_copy().is_some() && !receipts::unread(state, kept.id))
        .collect()
}

/// Record that the owner of the copy that came by `delivery` awaits it no
/// more, and delete the copy if nobody here has it.
pub fn copy_returned(tx: &Write<'_>, delivery: &DeliveryId) {
    let state = tx.state();
    let copy = copy_of(&state, delivery);
    let Some((id, owner)) = copy.and_then(|copy| Some((copy.id, copy.owner()?.clone()))) else {
        return;
    };
    record::change(tx, id, |kept| kept.share(Shared::ReturnedCopy { owner }));
    receipts::delete_without_recipients(tx, id);
}

/// Have `recipient` receive the alert at `place`, as `alert` says it wakes
/// and which copies of its files the recipient keeps. Returns its number.
pub(super) fn join(
    tx: &Write<'_>,
    place: i64,
    recipient: Option<&SpaceId>,
    alert: &NewAlert,
    for_user: bool,
) -> Result<i64> {
    let state = tx.state();
    let id = (record::at_place(&state, place))
        .context("the alert was withdrawn while it was sent")?
        .id;
    receipts::put(tx, Receipt::of(alert, id, recipient, for_user));
    Ok(id)
}

/// Have the space `recipient` receive the alert that `alert` joins in place
/// of the identical alert `earlier`, which it has not read. Returns the
/// joined alert's number.
pub fn join_instead(
    tx: &Write<'_>,
    earlier: i64,
    recipient: &SpaceId,
    alert: &NewAlert,
    place: i64,
    for_user: bool,
) -> Result<i64> {
    let state = tx.state();
    let had = receipts::received(&state, earlier, Some(recipient));
    let alert = NewAlert {
        wakes: alert.wakes || had.is_some_and(|had| had.wakes),
        ..alert.clone()
    };
    let for_user = for_user || had.is_some_and(|had| had.for_user);
    let id = join(tx, place, Some(recipient), &alert, for_user)?;
    // A copy's delivery stays its own, since it names the copy to withdraw.
    let copy = record::get(&state, earlier).is_some_and(Kept::is_copy);
    if !copy && receipts::receipts(&state, earlier).len() == 1 {
        deliveries::renumber(tx, earlier, id);
    }
    receipts::delete_for(tx, Some(recipient), [earlier]);
    Ok(id)
}

/// Record that the alert at `place` goes to `machine` under `delivery`,
/// before it is sent there, so a withdrawal reaches that machine whatever
/// comes of the request. Returns the alert's number and the delivery it goes
/// under, which stays the one it first went to another machine under.
pub fn send_to_machine(
    tx: &Write<'_>,
    place: i64,
    machine: &MemberId,
    delivery: DeliveryId,
) -> Result<(i64, DeliveryId)> {
    let state = tx.state();
    let kept =
        record::at_place(&state, place).context("the alert was withdrawn while it was sent")?;
    let (delivery, mut machines) = match kept.sent_elsewhere() {
        Some((delivery, machines)) => (delivery.clone(), machines.clone()),
        None => (delivery, BTreeSet::new()),
    };
    machines.insert(machine.clone());
    let shared = Shared::Sent {
        delivery: delivery.clone(),
        machines,
        read_by: kept.read_elsewhere().to_vec(),
    };
    record::change(tx, kept.id, |kept| kept.share(shared));
    Ok((kept.id, delivery))
}

/// The alert this machine sent to others under `delivery`.
pub fn sent_under<'s>(state: &'s State, delivery: &DeliveryId) -> Option<&'s Kept> {
    (record::records(state).into_iter())
        .find(|kept| (kept.sent_elsewhere()).is_some_and(|(sent, _)| sent == delivery))
}

/// Record that nobody on `machine` has the alert at `place` unread and that
/// `readers` there read it, and delete the alert once it has no recipient
/// left.
pub fn returned_from(tx: &Write<'_>, place: i64, machine: &MemberId, readers: Vec<AlertRecipient>) {
    let state = tx.state();
    let Some(kept) = record::at_place(&state, place) else {
        return;
    };
    let Some((delivery, machines)) = kept.sent_elsewhere() else {
        return;
    };
    let mut machines = machines.clone();
    if !machines.remove(machine) {
        return;
    }
    let mut read_by = kept.read_elsewhere().to_vec();
    read_by.extend(readers);
    let shared = Shared::Sent {
        delivery: delivery.clone(),
        machines,
        read_by,
    };
    record::change(tx, kept.id, |kept| kept.share(shared));
    receipts::delete_without_recipients(tx, kept.id);
}

/// The alerts numbered here that a machine may still have unread.
pub fn awaiting_machines(state: &State) -> Vec<&Kept> {
    (record::records(state).into_iter())
        .filter(|kept| (kept.sent_elsewhere()).is_some_and(|(_, machines)| !machines.is_empty()))
        .collect()
}

/// Delete the alert at `place` if no member of its set took it.
pub fn close(tx: &Write<'_>, place: i64) {
    if let Some(kept) = record::at_place(&tx.state(), place) {
        receipts::delete_without_recipients(tx, kept.id);
    }
}

#[cfg(test)]
mod tests;
