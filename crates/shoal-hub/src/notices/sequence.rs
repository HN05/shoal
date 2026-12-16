use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::{CompletionNotice, NoticeSequence, ThreadChange};
use shoal_store::{State, Write};

use super::cursor::{Channel, advance};

pub fn sequence(state: &State, opener: &SpaceId) -> NoticeSequence {
    let mut deferred = super::reservations::inherited(state, opener);
    if crate::pending_restores::pending(state, opener) || !deferred.is_empty() {
        deferred.extend(
            crate::outbox::deferred_ids(state)
                .filter_map(|(space, id)| (space == *opener).then_some(id)),
        );
    }
    NoticeSequence {
        issued: Channel::Issued.last(state),
        completion: super::provisional::Provisional::read(state, opener)
            .completion
            .or_else(|| completion(state, opener)),
        deferred,
    }
}

pub(crate) fn completion(state: &State, opener: &SpaceId) -> Option<CompletionNotice> {
    let done = Channel::Completed(opener.clone()).last(state);
    let undo = Channel::Undone(opener.clone()).last(state);
    if done > undo {
        Some(CompletionNotice::Completed(done))
    } else if undo > 0 {
        Some(CompletionNotice::Undone(undo))
    } else {
        None
    }
}

pub fn continue_sequence(
    tx: &Write<'_>,
    hub: bool,
    opener: &SpaceId,
    sequence: NoticeSequence,
) -> Result<()> {
    ensure!(
        sequence.issued <= i64::MAX as u64,
        "the package's notice sequence is out of range"
    );
    if let Some(previous) = sequence.completion {
        ensure!(
            (1..=sequence.issued).contains(&previous.number()),
            "the package's completion notice is outside its sequence"
        );
    }
    advance(tx, Channel::Issued, sequence.issued);
    if let Some(previous) = sequence.completion {
        if sequence
            .deferred
            .iter()
            .any(|id| id.number == previous.number())
        {
            let mut pending = super::provisional::Provisional::read(&tx.state(), opener);
            pending.completion = Some(previous);
            pending.save(tx, opener);
        } else {
            remember(tx, opener, previous.number(), previous.change());
        }
    }
    super::reservations::inherit(tx, hub, opener, sequence.deferred, sequence.issued)
}

pub(super) fn remember(tx: &Write<'_>, opener: &SpaceId, number: u64, change: ThreadChange) {
    let channel = match change {
        ThreadChange::Completed => Channel::Completed(opener.clone()),
        ThreadChange::Undone => Channel::Undone(opener.clone()),
        _ => return,
    };
    advance(tx, channel, number);
}
