//! How changes wait for their space and reach it: one unread alert at a
//! time tells of every change that waits, and the changes go once the
//! space read it.
use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::alerts::{kept_unread, retract_unread};
use shoal_ids::space_ids::SpaceId;
use shoal_ids::watch_ids::WatchId;
use shoal_protocol::time::UnixTime;
use shoal_selectors::Path;
use shoal_store::{State, Write};

use crate::daemon::Records;
use crate::identity::Identity;
use crate::observe::Access;
use crate::records::{self, Heard, SentAlert, StoredChange, StoredDelivery};
use crate::tell::{Told, Untold, tell};

/// Changes that wait for one space. The oldest go beyond as many, and the
/// next alert says how many did.
const MAX_WAITING: usize = 500;

pub(crate) struct NewChange {
    /// None where its watch ended.
    pub(crate) watch: Option<WatchId>,
    pub(crate) path: Path,
    pub(crate) heard: Heard,
}

pub(crate) fn append(tx: &Write<'_>, owner: &SpaceId, new: Vec<NewChange>) {
    if new.is_empty() {
        return;
    }
    let state = tx.state();
    let mut delivery = records::delivery(&state, owner);
    for change in new {
        let NewChange { watch, path, heard } = change;
        records::put_change(
            tx,
            StoredChange {
                owner: owner.clone(),
                number: delivery.next,
                watch,
                path,
                heard,
            },
        );
        delivery.next += 1;
    }
    let state = tx.state();
    let excess = in_excess(&records::changes_of(&state, owner), &delivery);
    delivery.dropped += excess.len() as u64;
    records::remove_changes(tx, owner, &excess);
    records::put_delivery(tx, delivery);
}

/// The oldest of `waiting` beyond those kept, but for those an alert tells
/// of already.
fn in_excess(waiting: &[&StoredChange], delivery: &StoredDelivery) -> Vec<i64> {
    let told = told_by(delivery);
    let untold: Vec<i64> = (waiting.iter())
        .map(|change| change.number)
        .filter(|number| !told.contains(number))
        .collect();
    let excess = untold.len().saturating_sub(MAX_WAITING);
    untold[..excess].to_vec()
}

fn told_by(delivery: &StoredDelivery) -> HashSet<i64> {
    (delivery.alert.iter())
        .flat_map(|sent| sent.changes.iter().copied())
        .collect()
}

/// What the space `owner` has yet to read, the oldest first.
pub(crate) fn unread<'s>(state: &'s State, owner: &SpaceId) -> Vec<&'s StoredChange> {
    let delivery = records::delivery(state, owner);
    let read = match &delivery.alert {
        Some(sent) if !kept_unread(state, sent.alert) => told_by(&delivery),
        Some(_) | None => HashSet::new(),
    };
    let mut changes = records::changes_of(state, owner);
    changes.retain(|change| !read.contains(&change.number));
    changes
}

/// Forget the changes the last alert told, once it is read; whether the
/// space can take another.
fn settle(tx: &Write<'_>, delivery: &mut StoredDelivery) -> bool {
    match &delivery.alert {
        Some(sent) if kept_unread(&tx.state(), sent.alert) => false,
        Some(sent) => {
            records::remove_changes(tx, &delivery.owner, &sent.changes);
            delivery.alert = None;
            true
        }
        None => true,
    }
}

/// Tell the space `owner` what waits for it, unless it has yet to read what
/// it was told last. Whether an alert was queued.
pub(crate) fn deliver(
    tx: &Write<'_>,
    others: &dyn Records,
    owner: &SpaceId,
    access: impl Fn(&Identity) -> Access,
) -> Result<bool> {
    let mut delivery = records::delivery(&tx.state(), owner);
    let mut queued = false;
    if settle(tx, &mut delivery) {
        let state = tx.state();
        let untold = Untold {
            changes: &records::changes_of(&state, owner),
            dropped: delivery.dropped,
            catching_up: delivery.catching_up,
        };
        match tell(&untold, access) {
            None => delivery.catching_up &= !untold.changes.is_empty(),
            Some(Told { message, changes }) => {
                if let Some(alert) = others.offer(tx, owner, message)? {
                    queued = true;
                    delivery.dropped = 0;
                    delivery.catching_up = false;
                    match owner.is_root() {
                        // The user hears of each, read or not.
                        true => records::remove_changes(tx, owner, &changes),
                        false => delivery.alert = Some(SentAlert { alert, changes }),
                    }
                }
            }
        }
    }
    records::put_delivery(tx, delivery);
    Ok(queued)
}

/// Stop reading and telling for the space `owner`, which is done. What it
/// has not read waits until its completion is undone.
pub fn suspend(tx: &Write<'_>, owner: &SpaceId, at: UnixTime) {
    let mut delivery = records::delivery(&tx.state(), owner);
    if let Some(sent) = delivery.alert.take()
        && !retract_unread(tx, sent.alert)
    {
        records::remove_changes(tx, owner, &sent.changes);
    }
    delivery.catching_up = false;
    records::put_delivery(tx, delivery);
    let state = tx.state();
    for watch in records::watches_of(&state, owner) {
        let mut watch = watch.clone();
        watch.suspend(at);
        records::put_watch(tx, watch);
    }
}

/// The next alert says that the space was done meanwhile.
pub(crate) fn catch_up(tx: &Write<'_>, owner: &SpaceId) {
    let mut delivery = records::delivery(&tx.state(), owner);
    delivery.catching_up = true;
    records::put_delivery(tx, delivery);
}

#[cfg(test)]
mod tests;
