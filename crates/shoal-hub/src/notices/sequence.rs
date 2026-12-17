use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::{CompletionNotice, NoticeSequence, ThreadChange};
use shoal_store::{State, Write};

use super::cursor::{Channel, CursorWriter, advance};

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
    reconcile(tx, opener, sequence.completion);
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

pub(crate) fn superseded(
    authored: u64,
    local: Option<CompletionNotice>,
    carried: Option<CompletionNotice>,
) -> bool {
    local.is_some_and(|previous| {
        previous.number() == authored
            && Some(previous) != carried
            && carried.is_none_or(|next| next.number() <= authored)
    })
}

fn reconcile(tx: &Write<'_>, opener: &SpaceId, carried: Option<CompletionNotice>) {
    let authored = Channel::Authored(opener.clone());
    let local = completion(&tx.state(), opener);
    if !superseded(authored.last(&tx.state()), local, carried) {
        return;
    }
    let writer = CursorWriter::new();
    for channel in [
        Channel::Applied(opener.clone()),
        Channel::Completed(opener.clone()),
        Channel::Undone(opener.clone()),
    ] {
        tx.remove(&writer, &channel.key());
    }
    if carried.is_some() || matches!(local, Some(CompletionNotice::Undone(_))) {
        tx.remove(&writer, &authored.key());
    }
}

pub(super) fn take_superseded_completion(tx: &Write<'_>, opener: &SpaceId) -> Option<ThreadChange> {
    let authored = Channel::Authored(opener.clone());
    if authored.last(&tx.state()) == 0 {
        return None;
    }
    tx.remove(&CursorWriter::new(), &authored.key());
    Some(ThreadChange::Undone)
}
