use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::notices::{CompletionNotice, NoticeId, PartyState, ThreadChange};
use shoal_store::{State, Write};

use super::{
    history::{self, Channel, HistoryKind, HistoryWriter, NoticeHistory},
    reservations::translated_order,
    sequence,
};

#[derive(Clone, Default, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Provisional {
    pub(crate) applied: u64,
    pub(crate) restored: u64,
    pub(crate) completion: Option<CompletionNotice>,
}

impl Provisional {
    pub(super) fn read(state: &State, space: &SpaceId) -> Self {
        let key = Channel::Provisional(space.clone(), Self::default()).key();
        match state.get::<HistoryKind>(&key).map(|row| &row.channel) {
            Some(Channel::Provisional(_, receipts)) => receipts.clone(),
            _ => Self::default(),
        }
    }

    pub(crate) fn pending(&self, change: ThreadChange) -> bool {
        match change {
            ThreadChange::Completed | ThreadChange::Undone => {
                self.applied != 0 || self.completion.is_some()
            }
            ThreadChange::Removed { .. } | ThreadChange::Restored => {
                self.applied != 0 || self.restored != 0
            }
        }
    }

    /// Where its space stands once the changes it holds follow `heard`. The
    /// hub orders them after every change it has, so they come last.
    pub(super) fn after(&self, heard: PartyState) -> PartyState {
        let completion = self.completion.map_or(0, CompletionNotice::number);
        // No completion or undo follows a removal before its restore.
        let removed = if self.applied != 0 && self.applied != completion {
            self.applied > self.restored
        } else {
            heard.is_removed() && self.applied == 0 && self.restored == 0
        };
        let finished = match self.completion {
            Some(CompletionNotice::Completed(_)) => true,
            Some(CompletionNotice::Undone(_)) => false,
            None => heard.has_finished(),
        };
        PartyState::new(removed, finished)
    }

    pub(crate) fn take_completion(&mut self) -> Option<ThreadChange> {
        let previous = self.completion?;
        if previous.number() <= self.applied {
            return None;
        }
        self.applied = previous.number();
        Some(previous.change())
    }

    pub(super) fn save(self, tx: &Write<'_>, space: &SpaceId) {
        let number = self
            .applied
            .max(self.restored)
            .max(self.completion.map_or(0, CompletionNotice::number));
        let channel = Channel::Provisional(space.clone(), self);
        if number == 0 {
            tx.remove(&HistoryWriter::new(), &channel.key());
        } else {
            history::save(tx, NoticeHistory { channel, number });
        }
    }
}

pub(super) fn record(tx: &Write<'_>, space: &SpaceId, number: u64, change: ThreadChange) {
    let mut receipts = Provisional::read(&tx.state(), space);
    if change == ThreadChange::Restored {
        receipts.restored = number;
    } else {
        receipts.applied = number;
    }
    match change {
        ThreadChange::Completed => receipts.completion = Some(CompletionNotice::Completed(number)),
        ThreadChange::Undone => receipts.completion = Some(CompletionNotice::Undone(number)),
        _ => {}
    }
    receipts.save(tx, space);
}

pub(super) fn confirm(tx: &Write<'_>, space: &SpaceId, assigned: &[(NoticeId, u64)]) {
    let mut receipts = Provisional::read(&tx.state(), space);
    for (local, channel) in [
        (&mut receipts.applied, Channel::Applied(space.clone())),
        (&mut receipts.restored, Channel::Restored(space.clone())),
    ] {
        if let Some(order) = translated_order(*local, assigned) {
            history::advance(tx, channel, order);
            *local = 0;
        }
    }
    if let Some(previous) = receipts.completion
        && let Some(order) = translated_order(previous.number(), assigned)
    {
        sequence::remember(tx, space, order, previous.change());
        receipts.completion = None;
    }
    receipts.save(tx, space);
}
