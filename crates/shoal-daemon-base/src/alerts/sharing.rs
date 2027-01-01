use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use shoal_ids::{delivery_ids::DeliveryId, member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::alerts::{AlertCopy, AlertRecipient};
use shoal_store::{State, Write};

use super::receipts::{self, Receipt};
use super::record::{self, Kept, Placed, Shared};
use super::{NewAlert, deliveries, numbering, places, withdrawn_copies};
use crate::time::UnixTime;

/// A caller whose set took nothing ends with [`close`].
pub fn open(tx: &Write<'_>, alert: &NewAlert) -> Result<i64> {
    let number = numbering::next(tx)?;
    let (id, seq) = places::next(tx, number);
    record::put(tx, Kept::of(alert, Placed { id, seq }));
    Ok(seq)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenedCopy {
    At(i64),
    Kept(i64),
    NumberHeld,
    Withdrawn,
}

/// Members join the copy in this transaction: one that nobody has unread goes
/// back to its owner.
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

pub fn copy_of<'s>(state: &'s State, delivery: &DeliveryId) -> Option<&'s Kept> {
    let id = deliveries::alert_of(state, delivery)?;
    record::get(state, id).filter(|kept| kept.is_copy())
}

pub fn withdraw_copy(tx: &Write<'_>, delivery: DeliveryId) {
    withdrawn_copies::record(tx, delivery, UnixTime::now());
}

pub fn holds_number(state: &State, kept: &Kept) -> bool {
    kept.shares_number() || receipts::unread(state, kept.id)
}

pub fn copies_to_return(state: &State) -> Vec<&Kept> {
    (record::records(state).into_iter())
        .filter(|kept| kept.awaited_copy().is_some() && !receipts::unread(state, kept.id))
        .collect()
}

pub fn copy_returned(tx: &Write<'_>, delivery: &DeliveryId) {
    let state = tx.state();
    let copy = copy_of(&state, delivery);
    let Some((id, owner)) = copy.and_then(|copy| Some((copy.id, copy.owner()?.clone()))) else {
        return;
    };
    record::change(tx, id, |kept| kept.share(Shared::ReturnedCopy { owner }));
    receipts::delete_without_recipients(tx, id);
}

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

/// Recorded before the alert is sent, so a withdrawal reaches that machine
/// whatever comes of the request.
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

pub fn sent_under<'s>(state: &'s State, delivery: &DeliveryId) -> Option<&'s Kept> {
    (record::records(state).into_iter())
        .find(|kept| (kept.sent_elsewhere()).is_some_and(|(sent, _)| sent == delivery))
}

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

pub fn awaiting_machines(state: &State) -> Vec<&Kept> {
    (record::records(state).into_iter())
        .filter(|kept| (kept.sent_elsewhere()).is_some_and(|(_, machines)| !machines.is_empty()))
        .collect()
}

pub fn close(tx: &Write<'_>, place: i64) {
    if let Some(kept) = record::at_place(&tx.state(), place) {
        receipts::delete_without_recipients(tx, kept.id);
    }
}

#[cfg(test)]
mod tests;
