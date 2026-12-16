use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::notices::{
    CompletionNotice, Deferred, NoticeId, Reservations, ThreadChange,
};
use shoal_store::{State, Write};

use super::cursor::{self, Channel, Cursor, CursorKind, CursorWriter};
use crate::outbox;

pub(crate) fn inherited(state: &State, space: &SpaceId) -> Vec<NoticeId> {
    let key = Channel::Inherited(space.clone(), Vec::new()).key();
    match state.get::<CursorKind>(&key).map(|row| &row.channel) {
        Some(Channel::Inherited(_, ids)) => ids.clone(),
        _ => Vec::new(),
    }
}

pub(crate) fn pending(state: &State) -> Deferred {
    let mut pending = BTreeMap::new();
    for row in state.all::<CursorKind>() {
        if let Channel::Inherited(space, ids) = &row.channel {
            pending.insert(space.clone(), ids.clone());
        }
    }
    for (space, id) in outbox::deferred_ids(state) {
        pending.entry(space).or_default().push(id);
    }
    pending
}

pub(crate) fn for_report(
    tx: &Write<'_>,
    mut pending: Deferred,
    claims: &[SpaceId],
    accepted: &[SpaceId],
) -> Result<Reservations> {
    pending.retain(|space, ids| {
        let refused = claims.contains(space) && !accepted.contains(space);
        !refused
            || already_reserved(
                ids.iter()
                    .map(|id| Channel::Reserved(space.clone(), id.clone()).last(&tx.state())),
            )
    });
    pending
        .into_iter()
        .map(|(space, ids)| {
            let assigned = reserve_for(tx, &space, ids)?;
            Ok((space, assigned))
        })
        .collect()
}

pub(crate) fn already_reserved(mut orders: impl Iterator<Item = u64>) -> bool {
    orders.all(|order| order != 0)
}

pub(crate) fn reserved_order(last: u64, existing: u64) -> Result<u64> {
    if existing != 0 {
        return Ok(existing);
    }
    last.checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("the notice sequence is exhausted"))
}

fn reserve_for(
    tx: &Write<'_>,
    space: &SpaceId,
    ids: Vec<NoticeId>,
) -> Result<Vec<(NoticeId, u64)>> {
    ids.into_iter()
        .map(|id| {
            let channel = Channel::Reserved(space.clone(), id.clone());
            let existing = channel.last(&tx.state());
            let number = reserved_order(super::floor(&tx.state()), existing)?;
            if existing == 0 {
                super::observe(tx, number);
                cursor::save(tx, Cursor { channel, number });
            }
            Ok((id, number))
        })
        .collect()
}

pub(super) fn inherit(
    tx: &Write<'_>,
    hub: bool,
    space: &SpaceId,
    ids: Vec<NoticeId>,
    issued: u64,
) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    ensure!(
        ids.iter().all(|id| (1..=issued).contains(&id.number))
            && ids.windows(2).all(|pair| pair[0].number < pair[1].number),
        "the package's deferred notices are outside their sequence"
    );
    if !hub {
        let channel = Channel::Inherited(space.clone(), ids);
        cursor::save(
            tx,
            Cursor {
                channel,
                number: issued,
            },
        );
    } else {
        let assigned = reserve_for(tx, space, ids)?;
        translate_completion(tx, space, &assigned);
    }
    Ok(())
}

pub(super) fn record_standalone(tx: &Write<'_>, space: &SpaceId, number: u64) {
    let mut ids = inherited(&tx.state(), space);
    if ids.is_empty() {
        return;
    }
    ids.push(NoticeId {
        sender: MemberId::generate(),
        number,
    });
    cursor::save(
        tx,
        Cursor {
            channel: Channel::Inherited(space.clone(), ids),
            number,
        },
    );
}

pub(super) fn order_pending(state: &State, space: &SpaceId, change: ThreadChange) -> bool {
    let ids = inherited(state, space);
    if (!ids.is_empty() || crate::pending_restores::pending(state, space))
        && outbox::supersedes(state, space, change)
    {
        return true;
    }
    if ids.is_empty() {
        return false;
    }
    let receipts = cursor::Receipts::read(state, space);
    let latest = match change {
        ThreadChange::Completed | ThreadChange::Undone => receipts.applied,
        ThreadChange::Removed { .. } | ThreadChange::Restored => {
            receipts.applied.max(receipts.restored)
        }
    };
    ids.iter().any(|id| id.number == latest)
}

pub(crate) fn confirm(tx: &Write<'_>, space: &SpaceId, assigned: &[(NoticeId, u64)]) -> Result<()> {
    let inherited = inherited(&tx.state(), space);
    let (prefix, local) = assigned.split_at(inherited.len());
    if !prefix.is_empty() {
        translate_completion(tx, space, prefix);
        translate_receipts(tx, space, prefix);
        let key = Channel::Inherited(space.clone(), inherited).key();
        tx.remove(&CursorWriter::new(), &key);
    }
    outbox::confirm(tx, space, local, assigned)
}

fn translate_receipts(tx: &Write<'_>, space: &SpaceId, assigned: &[(NoticeId, u64)]) {
    for channel in [
        Channel::Applied(space.clone()),
        Channel::Restored(space.clone()),
    ] {
        let local = channel.last(&tx.state());
        if let Some(order) = translated_order(local, assigned) {
            cursor::advance(tx, channel, order);
        }
    }
}

pub(crate) fn translated_order(number: u64, assigned: &[(NoticeId, u64)]) -> Option<u64> {
    assigned
        .iter()
        .find_map(|(id, order)| (id.number == number).then_some(*order))
}

pub(crate) fn translated(
    completion: CompletionNotice,
    assigned: &[(NoticeId, u64)],
) -> CompletionNotice {
    let Some(order) = translated_order(completion.number(), assigned) else {
        return completion;
    };
    match completion {
        CompletionNotice::Completed(_) => CompletionNotice::Completed(order),
        CompletionNotice::Undone(_) => CompletionNotice::Undone(order),
    }
}

fn translate_completion(tx: &Write<'_>, space: &SpaceId, assigned: &[(NoticeId, u64)]) {
    if let Some(completion) = super::sequence::completion(&tx.state(), space) {
        let completion = translated(completion, assigned);
        super::sequence::remember(tx, space, completion.number(), completion.change());
    }
}

#[cfg(test)]
mod tests;
