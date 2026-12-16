use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{
    link::Call,
    notices::{Notice, ThreadChange},
};
use shoal_store::{State, Write};

use super::{OutboxKind, remove_outbox};
use crate::{kept_messages, membership, notices};

fn waiting(state: &State, opener: &SpaceId) -> Vec<(i64, ThreadChange)> {
    let Some(joined) = membership::load(state).filter(|joined| !joined.revoked) else {
        return Vec::new();
    };
    state
        .all::<OutboxKind>()
        .filter_map(|row| {
            let Call::SubmitNotice {
                member: Some(sender),
                number: None,
                notice:
                    Notice::Threads {
                        opener: space,
                        change,
                        ..
                    },
            } = kept_messages::take(&row.call).ok()?
            else {
                return None;
            };
            (space == *opener && sender == joined.membership.member).then_some((row.seq, change))
        })
        .collect()
}

pub(crate) fn supersedes(state: &State, opener: &SpaceId, incoming: ThreadChange) -> bool {
    let changes = waiting(state, opener);
    match incoming {
        ThreadChange::Restored | ThreadChange::Removed { .. } => !changes.is_empty(),
        ThreadChange::Completed | ThreadChange::Undone => changes
            .iter()
            .any(|(_, change)| matches!(change, ThreadChange::Completed | ThreadChange::Undone)),
    }
}

pub(crate) fn confirm(tx: &Write<'_>, opener: &SpaceId) -> Result<()> {
    let pending = waiting(&tx.state(), opener);
    let mut completion = None;
    for (seq, mut change) in pending {
        if let ThreadChange::Removed {
            completion: previous,
        } = &mut change
            && completion.is_some()
        {
            *previous = completion;
        }
        let notice = Notice::Threads {
            opener: opener.clone(),
            order: None,
            change,
        };
        remove_outbox(tx, seq);
        notices::record(tx, false, notice)?;
        if matches!(change, ThreadChange::Completed | ThreadChange::Undone) {
            completion = notices::sequence(&tx.state(), opener).completion;
        }
    }
    Ok(())
}
