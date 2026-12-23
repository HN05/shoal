use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
};

use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{
        catch_up::Delivery,
        changes::{Change, Changes},
        cursors::{Cursor, LogId},
    },
};

use super::deliveries;

/// The batches of this machine's view a copy resumes from, enough for a
/// link that drops briefly. A copy further behind takes a snapshot, whose
/// unchanged records the hub does not number again.
pub(crate) const KEPT_BATCHES: usize = 1024;

/// The latest batches of this machine's view that change a state record,
/// once a copy took a snapshot, so that it resumes from the cursor it holds
/// rather than take another.
#[derive(Debug)]
pub(crate) struct ViewBatches {
    /// How many batches it keeps.
    capacity: usize,
    /// Whether a copy asked for a snapshot, before which nothing resumes.
    wanted: bool,
    /// The view's log, which the first snapshot names.
    log: Option<LogId>,
    /// The kept batches hold every change numbered after it; none while a
    /// lost batch leaves them short of any snapshot.
    from: Option<Sequence>,
    batches: VecDeque<Arc<Changes>>,
    /// How often it forgot the batches, so a snapshot read across that
    /// leaves them short.
    forgotten: u64,
}

/// What brings a copy up to date.
#[derive(Debug)]
pub(crate) enum Resume {
    /// The kept batches after the copy's cursor, oldest first.
    Batches(Vec<Delivery>),
    /// The kept batches do not continue the copy's cursor.
    Snapshot,
}

impl Default for ViewBatches {
    fn default() -> Self {
        Self::keeping(KEPT_BATCHES)
    }
}

impl ViewBatches {
    pub(crate) fn keeping(capacity: usize) -> Self {
        Self {
            capacity,
            wanted: false,
            log: None,
            from: None,
            batches: VecDeque::new(),
            forgotten: 0,
        }
    }

    /// Keep `batch` of the view once a copy asked for a snapshot, unless
    /// it changes no state record.
    pub(crate) fn received(&mut self, batch: &Arc<Changes>) {
        if !self.wanted || self.from.is_some_and(|from| batch.sequence <= from) {
            return;
        }
        if !batch.changes.iter().any(deliveries::changes_state) {
            return;
        }
        self.batches.push_back(batch.clone());
        if self.batches.len() > self.capacity
            && let Some(dropped) = self.batches.pop_front()
        {
            self.from = self.from.map(|_| dropped.sequence);
        }
    }

    /// Forget the kept batches, once some of the view's batches never
    /// reached them, or before they first follow the view.
    pub(crate) fn forget(&mut self) {
        self.batches.clear();
        self.from = None;
        self.forgotten += 1;
    }

    /// Start keeping batches for a copy that takes a snapshot, and say how
    /// often they were forgotten before it reads one.
    pub(crate) fn want_snapshot(&mut self) -> u64 {
        self.wanted = true;
        self.forgotten
    }

    /// Take a snapshot of the view at `cursor`, read once it had forgotten
    /// the batches `forgotten` times. Every later batch reaches the kept
    /// ones, so they continue it unless it forgot them meanwhile.
    pub(crate) fn snapshot_taken(&mut self, forgotten: u64, cursor: &Cursor) {
        if forgotten != self.forgotten || self.from.is_some() {
            return;
        }
        self.log = Some(cursor.log.clone());
        self.from = Some(cursor.sequence);
        (self.batches).retain(|batch| batch.sequence > cursor.sequence);
    }

    /// What brings a copy that holds this machine's records through
    /// `held` up to date.
    pub(crate) fn resume(&self, held: Option<&Cursor>) -> Resume {
        let Some((held, batches)) = self.after(held) else {
            return Resume::Snapshot;
        };
        let mut after = held.sequence;
        let batches = batches.map(|batch| {
            let cursor = Cursor {
                sequence: batch.sequence,
                ..held.clone()
            };
            let after = std::mem::replace(&mut after, batch.sequence);
            Delivery::Batch {
                after,
                cursor,
                changes: deliveries::state_changes(&batch.changes),
            }
        });
        Resume::Batches(batches.collect())
    }

    /// What a stream's first delivery to a copy through `held` brings: one
    /// batch through the last kept one, with each record's latest change,
    /// so the copy holds the view once the hub takes it. A copy that holds
    /// every kept batch gets an empty batch at its cursor, so the hub
    /// learns that its rows are current.
    pub(crate) fn first(&self, held: Option<&Cursor>) -> Resume {
        let Some((held, batches)) = self.after(held) else {
            return Resume::Snapshot;
        };
        let mut cursor = held.clone();
        let mut changes = Vec::new();
        for batch in batches {
            cursor.sequence = batch.sequence;
            changes.extend(deliveries::state_changes(&batch.changes));
        }
        Resume::Batches(vec![Delivery::Batch {
            after: held.sequence,
            cursor,
            changes: latest(changes),
        }])
    }

    #[cfg(test)]
    pub(crate) fn kept(&self) -> impl Iterator<Item = (Sequence, Vec<Change>)> {
        (self.batches.iter())
            .map(|batch| (batch.sequence, deliveries::state_changes(&batch.changes)))
    }

    #[cfg(test)]
    pub(crate) fn wanted(&self) -> bool {
        self.wanted
    }

    #[cfg(test)]
    pub(crate) fn kept_from(&self) -> Option<Sequence> {
        self.from
    }

    /// The kept batches after `held`, when they continue it.
    fn after<'a>(
        &'a self,
        held: Option<&'a Cursor>,
    ) -> Option<(&'a Cursor, impl Iterator<Item = &'a Arc<Changes>>)> {
        let held = held.filter(|held| self.continue_from(held))?;
        let batches = (self.batches.iter()).filter(|batch| batch.sequence > held.sequence);
        Some((held, batches))
    }

    fn continue_from(&self, held: &Cursor) -> bool {
        self.log.as_ref() == Some(&held.log) && self.from.is_some_and(|from| from <= held.sequence)
    }
}

/// Each record's last change among `changes`, in the order of those last
/// changes.
fn latest(changes: Vec<Change>) -> Vec<Change> {
    let mut seen = HashSet::new();
    let mut latest: Vec<Change> = (changes.into_iter().rev())
        .filter(|change| seen.insert(change.key()))
        .collect();
    latest.reverse();
    latest
}

#[cfg(test)]
mod tests;
