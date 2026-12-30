//! What a package's source had heard of the parties of the threads it
//! carries, as `docs/design/moves.md#threads` describes and
//! `specs/carried_threads.qnt` models. The source applies no change it takes
//! after packing to the carried threads, and this machine may take such a
//! change before they arrive.
use std::collections::BTreeMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::{CarriedParty, Heard, PartyState};
use shoal_store::{State, Write};

use super::history::{self, Channel, HistoryWriter, NoticeHistory, Receipts};
use super::provisional::Provisional;

/// A machine keeps the last number of each kind of change, which tells where
/// the change notices of `opener` it took left it.
pub fn heard(state: &State, opener: &SpaceId) -> Heard {
    let last = |channel: Channel| channel.last(state);
    let receipts = Receipts::read(state, opener);
    let completed = last(Channel::Completed(opener.clone()));
    let undone = last(Channel::Undone(opener.clone()));
    let finished = completed > undone;
    // The applied number counts removals beside completions and undos, and
    // no completion or undo follows a removal before its restore.
    let removed = receipts.applied != completed
        && receipts.applied != undone
        && receipts.applied > receipts.restored;
    Heard {
        through: receipts.applied.max(receipts.restored),
        state: PartyState::new(removed, finished),
    }
}

/// Kept until the restore of `space` numbers its threads, replacing what an
/// earlier import of it kept. It marks the restore as the arrival of a
/// package even with no parties.
pub fn keep(tx: &Write<'_>, space: &SpaceId, heard: BTreeMap<SpaceId, Heard>) {
    let number = (heard.values()).map(|heard| heard.through).max();
    let channel = Channel::Carried(space.clone(), heard);
    let number = number.unwrap_or(0);
    history::save(tx, NoticeHistory { channel, number });
}

/// None unless `space` arrived in a package. Else the parties of its
/// threads, each where the later of its source and this machine heard it
/// left it, followed by the changes this machine made that the hub has yet to
/// order.
pub fn take(tx: &Write<'_>, space: &SpaceId) -> Option<BTreeMap<SpaceId, CarriedParty>> {
    let key = Channel::Carried(space.clone(), BTreeMap::new()).key();
    let carried = match tx.state().get::<history::HistoryKind>(&key) {
        Some(NoticeHistory {
            channel: Channel::Carried(_, carried),
            ..
        }) => carried.clone(),
        _ => return None,
    };
    tx.remove(&HistoryWriter::new(), &key);
    let state = tx.state();
    let parties = (carried.into_iter()).map(|(party, there)| {
        let here = heard(&state, &party);
        let latest = if here.through > there.through {
            here
        } else {
            there
        };
        let state = Provisional::read(&state, &party).after(latest.state);
        let changed = state != there.state;
        (party, CarriedParty { state, changed })
    });
    Some(parties.collect())
}

#[cfg(test)]
mod tests;
