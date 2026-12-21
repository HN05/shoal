use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::notices::{
    CompletionNotice, Deferred, NoticeId, Reservations, ThreadChange,
};
use shoal_store::{State, Write};

use super::history::{self, Channel, HistoryKind, HistoryWriter, NoticeHistory};
use crate::outbox;

pub(crate) fn inherited(state: &State, space: &SpaceId) -> Vec<NoticeId> {
    let key = Channel::Inherited(space.clone(), Vec::new()).key();
    match state.get::<HistoryKind>(&key).map(|row| &row.channel) {
        Some(Channel::Inherited(_, ids)) => ids.clone(),
        _ => Vec::new(),
    }
}

pub(crate) fn pending(state: &State) -> Deferred {
    let mut pending = BTreeMap::new();
    for row in history::pending(state) {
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
        let ids = pending.entry(space).or_default();
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    pending
}

pub(crate) fn leave(tx: &Write<'_>) {
    let pending = pending(&tx.state());
    for (space, ids) in pending {
        let channel = Channel::Inherited(space, ids);
        history::save(
            tx,
            NoticeHistory {
                channel,
                number: super::floor(&tx.state()),
            },
        );
    }
}

pub(crate) fn for_report(
    tx: &Write<'_>,
    pending: Deferred,
    claims: &[SpaceId],
    accepted: &[SpaceId],
) -> Result<Reservations> {
    let mut reservations = Reservations::new();
    for (space, ids) in pending {
        let refused = claims.contains(&space) && !accepted.contains(&space);
        let assigned = reserve_for(tx, &space, ids, refused)?;
        if !assigned.is_empty() {
            reservations.insert(space, assigned);
        }
    }
    Ok(reservations)
}

pub(crate) struct Plan {
    pub(crate) floor: u64,
    pub(crate) assigned: Vec<(NoticeId, u64)>,
    writes: Vec<(NoticeId, u64)>,
}

pub(crate) fn plan(mut floor: u64, pending: Vec<(NoticeId, u64)>, refused: bool) -> Result<Plan> {
    let mut assigned = Vec::new();
    let mut writes = Vec::new();
    let mut allocated = BTreeMap::new();
    for (id, existing) in pending {
        let key = (id.sender.clone(), id.number);
        let order = if existing != 0 {
            existing
        } else if refused {
            break;
        } else if let Some(&order) = allocated.get(&key) {
            order
        } else {
            floor = history::next_number(floor)?;
            allocated.insert(key, floor);
            writes.push((id.clone(), floor));
            floor
        };
        assigned.push((id, order));
    }
    Ok(Plan {
        floor,
        assigned,
        writes,
    })
}

fn reserve_for(
    tx: &Write<'_>,
    space: &SpaceId,
    ids: Vec<NoticeId>,
    refused: bool,
) -> Result<Vec<(NoticeId, u64)>> {
    let state = tx.state();
    let pending = ids
        .into_iter()
        .map(|id| {
            let existing = Channel::Reserved(space.clone(), id.clone()).last(&state);
            (id, existing)
        })
        .collect();
    let plan = plan(super::floor(&state), pending, refused)?;
    super::observe(tx, plan.floor);
    for (id, number) in plan.writes {
        let channel = Channel::Reserved(space.clone(), id);
        history::save(tx, NoticeHistory { channel, number });
    }
    Ok(plan.assigned)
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
        history::save(
            tx,
            NoticeHistory {
                channel,
                number: issued,
            },
        );
    } else {
        let assigned = reserve_for(tx, space, ids, false)?;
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
    let assigned = reserve_for(tx, space, ids, false)?;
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
    history::save(
        tx,
        NoticeHistory {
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
    let complete = outbox::confirm(tx, space, assigned)?;
    if complete {
        super::provisional::confirm(tx, space, assigned);
        if !inherited.is_empty() {
            let key = Channel::Inherited(space.clone(), inherited).key();
            tx.remove(&HistoryWriter::new(), &key);
        }
    } else if let Some((last, _)) = local.last() {
        // Later removals can still refer to these changes by their provisional numbers.
        let ids = assigned.iter().map(|(id, _)| id.clone()).collect();
        let channel = Channel::Inherited(space.clone(), ids);
        history::save(
            tx,
            NoticeHistory {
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
