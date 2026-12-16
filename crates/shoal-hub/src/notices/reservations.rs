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
    with_local_ids(pending, outbox::deferred_ids(state))
}

pub(crate) fn with_local_ids(
    mut pending: Deferred,
    local: impl Iterator<Item = (SpaceId, NoticeId)>,
) -> Deferred {
    for (space, id) in local {
        pending.entry(space).or_default().push(id);
    }
    pending
}

pub(crate) fn leave(tx: &Write<'_>) {
    let pending = pending(&tx.state());
    for (space, ids) in pending {
        let channel = Channel::Inherited(space, ids);
        cursor::save(
            tx,
            Cursor {
                channel,
                number: super::floor(&tx.state()),
            },
        );
    }
}

pub(crate) fn for_report(
    tx: &Write<'_>,
    mut pending: Deferred,
    claims: &[SpaceId],
    accepted: &[SpaceId],
) -> Result<Reservations> {
    pending.retain(|space, ids| {
        let refused = claims.contains(space) && !accepted.contains(space);
        if refused {
            let orders = ids
                .iter()
                .map(|id| Channel::Reserved(space.clone(), id.clone()).last(&tx.state()));
            ids.truncate(reserved_prefix(orders));
        }
        !ids.is_empty()
    });
    pending
        .into_iter()
        .map(|(space, ids)| {
            let assigned = reserve_for(tx, &space, ids)?;
            Ok((space, assigned))
        })
        .collect()
}

pub(crate) fn reserved_prefix(orders: impl Iterator<Item = u64>) -> usize {
    orders.take_while(|order| *order != 0).count()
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
        super::provisional::confirm(tx, space, &assigned);
    }
    Ok(())
}

pub(super) fn reserve_inherited(
    tx: &Write<'_>,
    space: &SpaceId,
    change: &mut ThreadChange,
) -> Result<()> {
    let ids = inherited(&tx.state(), space);
    if ids.is_empty() {
        return Ok(());
    }
    let assigned = reserve_for(tx, space, ids)?;
    confirm(tx, space, &assigned)?;
    translate_removal(change, &assigned);
    Ok(())
}

pub(crate) fn translate_removal(change: &mut ThreadChange, assigned: &[(NoticeId, u64)]) {
    if let ThreadChange::Removed {
        completion: Some(previous),
    } = change
    {
        *previous = translated(*previous, assigned);
    }
}

pub(super) fn record_standalone(tx: &Write<'_>, space: &SpaceId, number: u64) -> bool {
    let mut ids = inherited(&tx.state(), space);
    if ids.is_empty() {
        return false;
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
    true
}

pub(crate) fn confirm(tx: &Write<'_>, space: &SpaceId, assigned: &[(NoticeId, u64)]) -> Result<()> {
    let inherited = inherited(&tx.state(), space);
    let Some(local) = assigned.get(inherited.len()..) else {
        return Ok(());
    };
    let complete = outbox::confirm(tx, space, local, assigned)?;
    if complete {
        super::provisional::confirm(tx, space, assigned);
        if !inherited.is_empty() {
            let key = Channel::Inherited(space.clone(), inherited).key();
            tx.remove(&CursorWriter::new(), &key);
        }
    } else if let Some((last, _)) = local.last() {
        // Later removals can still refer to these changes by their provisional numbers.
        let ids = assigned.iter().map(|(id, _)| id.clone()).collect();
        let channel = Channel::Inherited(space.clone(), ids);
        cursor::save(
            tx,
            Cursor {
                channel,
                number: last.number,
            },
        );
    }
    Ok(())
}

pub(crate) fn translated_order(number: u64, assigned: &[(NoticeId, u64)]) -> Option<u64> {
    assigned
        .iter()
        .find_map(|(id, order)| (id.number == number).then_some(*order))
}

fn translated(completion: CompletionNotice, assigned: &[(NoticeId, u64)]) -> CompletionNotice {
    let Some(order) = translated_order(completion.number(), assigned) else {
        return completion;
    };
    match completion {
        CompletionNotice::Completed(_) => CompletionNotice::Completed(order),
        CompletionNotice::Undone(_) => CompletionNotice::Undone(order),
    }
}

#[cfg(test)]
mod tests;
