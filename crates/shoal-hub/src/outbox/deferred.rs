use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{
    link::Call,
    notices::{Notice, NoticeId, ThreadChange},
};
use shoal_store::{State, Write};

use super::{OutboxKind, push_outbox, remove_outbox};
use crate::{kept_messages, membership, notices, pending_restores};

pub(crate) fn defer(state: &State, notice: &mut Notice, number: u64) -> bool {
    let Notice::Threads { opener, order, .. } = notice else {
        return false;
    };
    if pending_restores::pending(state, opener)
        || !notices::reservations::inherited(state, opener).is_empty()
    {
        *order = Some(number);
        return true;
    }
    false
}

struct Waiting {
    seq: i64,
    opener: SpaceId,
    id: NoticeId,
    change: ThreadChange,
}

fn waiting(state: &State) -> impl Iterator<Item = Waiting> + '_ {
    let joined = membership::load(state).filter(|joined| !joined.revoked);
    state.all::<OutboxKind>().filter_map(move |row| {
        let member = &joined.as_ref()?.membership.member;
        let Call::SubmitNotice {
            member: Some(sender),
            number: None,
            notice:
                Notice::Threads {
                    opener,
                    order: Some(number),
                    change,
                },
        } = kept_messages::take(&row.call).ok()?
        else {
            return None;
        };
        (sender == *member).then_some(Waiting {
            seq: row.seq,
            opener,
            id: NoticeId { sender, number },
            change,
        })
    })
}

pub(crate) fn deferred_ids(state: &State) -> impl Iterator<Item = (SpaceId, NoticeId)> + '_ {
    waiting(state).map(|row| (row.opener, row.id))
}

pub(crate) fn reconcile_deferred(tx: &Write<'_>, opener: &SpaceId, carried: &[NoticeId]) {
    let superseded: Vec<_> = waiting(&tx.state())
        .filter(|row| {
            row.opener == *opener && notices::sequence::superseded_deferred(&row.id, carried)
        })
        .map(|row| row.seq)
        .collect();
    for seq in superseded {
        remove_outbox(tx, seq);
    }
}

pub(crate) fn confirm(
    tx: &Write<'_>,
    opener: &SpaceId,
    history: &[(NoticeId, u64)],
) -> Result<bool> {
    let pending: Vec<_> = waiting(&tx.state())
        .filter(|row| row.opener == *opener)
        .collect();
    let assigned: Vec<_> = history
        .iter()
        .filter(|(id, _)| pending.iter().any(|row| row.id == *id))
        .collect();
    let complete = pending.len() == assigned.len();
    for (row, (id, order)) in pending.into_iter().zip(assigned) {
        ensure!(row.id == *id, "the deferred notice order changed");
        let mut change = row.change;
        notices::reservations::translate_removal(&mut change, history);
        notices::record_local_change(tx, opener, *order, change);
        let call = Call::SubmitNotice {
            member: Some(id.sender.clone()),
            number: Some(notices::history::issue(tx)?),
            notice: Notice::Threads {
                opener: opener.clone(),
                order: Some(*order),
                change,
            },
        };
        remove_outbox(tx, row.seq);
        push_outbox(tx, &call)?;
    }
    Ok(complete)
}
