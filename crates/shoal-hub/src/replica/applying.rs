use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, anyhow};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    change_log::Sequence,
    subscriptions::{
        catch_up::Delivery,
        changes::{Change, Member},
        cursors::Cursor,
    },
};
use shoal_replica::session::{Judgement, judge};

use super::rows::StoredRow;
use crate::kept_messages;
use crate::time::UnixTime;

/// The rows the hub holds of one machine, by record kind and ID.
pub(crate) type Held<'a> = BTreeMap<(String, String), &'a StoredRow>;

/// What a machine's delivery of its records does to the hub's rows.
#[derive(Debug)]
pub(crate) enum Taken {
    /// The rows that changed, each numbered with the sequence number the
    /// decision was given, and how far the rows then hold the machine.
    Applied {
        rows: Vec<StoredRow>,
        pushed: Cursor,
    },
    /// The rows already hold what the delivery brings, or newer.
    Held,
    /// The delivery does not continue what the rows hold, so the machine
    /// sends from the cursor the hub holds instead.
    Refused,
}

impl Taken {
    /// Whether the push it came on goes on, so the rows hold the machine
    /// as far as the push brought them.
    pub(crate) fn continues(&self) -> bool {
        matches!(self, Self::Applied { .. } | Self::Held)
    }
}

/// Take `delivery` of the machine whose rows `held` and cursor `pushed`
/// are into rows numbered `sequence`. A record that a row holds as sent
/// gets no new number, so a snapshot after a restart changes only the
/// records that differ.
pub(crate) fn take(
    held: &Held<'_>,
    pushed: Option<&Cursor>,
    delivery: Delivery,
    sequence: Sequence,
    now: UnixTime,
) -> Result<Taken> {
    match judge(pushed, &delivery) {
        Judgement::Apply => {}
        Judgement::Stale => return Ok(Taken::Held),
        Judgement::Resync(_) => return Ok(Taken::Refused),
    }
    let cursor = delivery.cursor().clone();
    let machine = (cursor.machine.clone()).ok_or_else(|| anyhow!("a delivery names no machine"))?;
    let numbering = Numbering {
        machine: &machine,
        sequence,
        now,
    };
    let mut rows = Vec::new();
    let changes = match delivery {
        Delivery::Snapshot { members, .. } => {
            let present = present(&members);
            rows.extend(numbering.unknown_gone(held, &present));
            snapshot_changes(held, &present, members)
        }
        Delivery::Batch { changes, .. } => changes,
    };
    for change in changes {
        rows.extend(numbering.row(held, &change)?);
    }
    Ok(Taken::Applied {
        rows,
        pushed: cursor,
    })
}

/// The kind and ID of each record of a snapshot.
fn present(members: &[Member]) -> BTreeSet<(String, String)> {
    (members.iter())
        .map(|member| {
            let key = member.record.key();
            (key.kind.as_str().to_owned(), key.id)
        })
        .collect()
}

/// The rows a snapshot of records `present` lacks and does not yet mark
/// removed.
fn gone<'a>(
    held: &'a Held<'_>,
    present: &'a BTreeSet<(String, String)>,
) -> impl Iterator<Item = &'a StoredRow> {
    (held.iter())
        .filter(|(key, row)| !row.removed() && !present.contains(*key))
        .map(|(_, row)| *row)
}

/// A snapshot's records, and the removal of each record a row holds that
/// it lacks.
fn snapshot_changes(
    held: &Held<'_>,
    present: &BTreeSet<(String, String)>,
    members: Vec<Member>,
) -> Vec<Change> {
    let gone = gone(held, present).filter_map(|row| Some(Change::Remove(row.record_key()?)));
    let puts = (members.into_iter()).map(|member| Change::Put(Box::new(member)));
    gone.chain(puts).collect()
}

struct Numbering<'a> {
    machine: &'a MemberId,
    sequence: Sequence,
    now: UnixTime,
}

impl Numbering<'_> {
    /// The removal markers of the rows of kinds this release lacks that a
    /// snapshot of records `present` lacks, which no [`Change`] can name.
    fn unknown_gone(
        &self,
        held: &Held<'_>,
        present: &BTreeSet<(String, String)>,
    ) -> Vec<StoredRow> {
        (gone(held, present).filter(|row| row.record_key().is_none()))
            .map(|row| StoredRow {
                removed_at: Some(self.now),
                sequence: self.sequence,
                ..row.clone()
            })
            .collect()
    }

    /// The row that records `change`, unless the held row records it
    /// already: the same record as sent, or a removal of a record the hub
    /// holds no row of.
    fn row(&self, held: &Held<'_>, change: &Change) -> Result<Option<StoredRow>> {
        let key = change.key();
        let held = held.get(&(key.kind.as_str().to_owned(), key.id));
        let removed_at = match change {
            Change::Put(_) => None,
            Change::Remove(_) if held.is_none_or(|held| held.removed()) => return Ok(None),
            Change::Remove(_) => Some(self.now),
        };
        let kept = kept_messages::keep(change)?;
        if let Some(held) = held
            && !held.removed()
            && removed_at.is_none()
            && held.change == kept
        {
            return Ok(None);
        }
        let key = change.key();
        Ok(Some(StoredRow::kept(
            self.machine,
            key,
            kept,
            removed_at,
            self.sequence,
        )))
    }
}

#[cfg(test)]
mod tests;
