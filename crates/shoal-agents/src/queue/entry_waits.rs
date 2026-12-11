//! What each waiting entry waits for, as the queue lists it: what the last
//! admission pass saw, brought up to date with the entry's blockers.
use std::collections::HashMap;

use shoal_ids::queue_entry_ids::QueueEntryId;

use super::waits::WaitReason;
use crate::model::{EntryWait, HeldBy, HoldCause};

/// What each entry a pass saw wait waited for, from the `reasons` the pass
/// names, what held back the entries it `held` and what `held_machine`, if
/// anything, held every heavy start.
pub fn seen_waits(
    reasons: &HashMap<QueueEntryId, WaitReason>,
    held: &HashMap<QueueEntryId, HeldBy>,
    held_machine: Option<&HoldCause>,
) -> HashMap<QueueEntryId, EntryWait> {
    (reasons.iter())
        .map(|(id, reason)| {
            let wait = seen_wait(*reason, held.get(id), held_machine);
            (id.clone(), wait)
        })
        .collect()
}

/// What an entry that `reason` held back at a pass waited for, `held` being
/// what the pass named for it, and `held_machine` the hold of the machine.
fn seen_wait(
    reason: WaitReason,
    held: Option<&HeldBy>,
    held_machine: Option<&HoldCause>,
) -> EntryWait {
    let held_by = match (reason, held) {
        (WaitReason::Blocked, _) => return EntryWait::Blocked,
        (WaitReason::Recovery, _) => HeldBy::Recovery,
        (_, Some(held)) => held.clone(),
        (WaitReason::Update, None) => return EntryWait::WaitsForUpdate,
        (_, None) => return EntryWait::Next,
    };
    let machine = held_machine.filter(|cause| explains(cause, &held_by));
    EntryWait::Held {
        machine: machine.cloned(),
        held_by,
    }
}

/// Whether the machine's hold `cause` is what `held` an entry back: memory
/// holds what waits for memory, for memory pressure or for builds that wait
/// for memory, disk what waits for disk, a missing memory reading what waits
/// for memory or for that reading, and each what waits for healthy readings
/// after a stop.
fn explains(cause: &HoldCause, held: &HeldBy) -> bool {
    let memory = matches!(
        held,
        HeldBy::Memory { .. }
            | HeldBy::Booked { .. }
            | HeldBy::BehindBooking { .. }
            | HeldBy::BehindBuild
            | HeldBy::Unestimated
            | HeldBy::BehindUnestimated
    );
    match cause {
        HoldCause::Memory { .. } | HoldCause::NativeMemory { .. } => {
            memory || matches!(held, HeldBy::Pressure | HeldBy::Recovery)
        }
        HoldCause::Disk { .. } => matches!(held, HeldBy::Disk | HeldBy::Recovery),
        HoldCause::Reading { reading } => {
            memory
                || matches!(held, HeldBy::Reading { reading: missing } if missing == reading)
                || matches!(held, HeldBy::Recovery)
        }
    }
}

/// How many of `waits` the machine's memory holds.
pub fn held_for_memory<'a>(waits: impl Iterator<Item = &'a EntryWait>) -> usize {
    waits
        .filter(|wait| {
            matches!(
                wait,
                EntryWait::Held {
                    machine: Some(HoldCause::Memory { .. } | HoldCause::NativeMemory { .. }),
                    ..
                }
            )
        })
        .count()
}

/// What blocks a waiting entry as the queue lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blockers {
    None,
    /// What blocks the space of a restore its space's blockers stopped,
    /// which a message may wake past while they remain.
    OfSpace,
    /// The entry's own blockers, which keep it from every pass.
    OfEntry,
}

impl Blockers {
    /// What blocks an entry with its `own` blockers, a restore its space's
    /// blockers stopped once those are `space`.
    pub fn of(own: &[String], space: Option<&[String]>) -> Self {
        if !own.is_empty() {
            Self::OfEntry
        } else if space.is_some_and(|space| !space.is_empty()) {
            Self::OfSpace
        } else {
            Self::None
        }
    }
}

/// What a waiting entry waits for as the queue lists it: its own
/// `blockers` while any remain, else what the last pass `seen` it wait for.
/// A hold the pass named stands while its space stays blocked, since the
/// pass admits a woken restore whatever blocks its space; otherwise a
/// blocked space keeps it blocked. A start is next once what the pass saw
/// no longer holds: its blockers cleared, or its agent no longer
/// `waits_for_update`, being no longer asleep. An entry no pass saw yet
/// waits for an update where its agent sleeps, and is otherwise next.
pub fn listed_wait(
    blockers: Blockers,
    seen: Option<EntryWait>,
    waits_for_update: bool,
) -> EntryWait {
    match (blockers, seen) {
        (Blockers::OfEntry, _) => EntryWait::Blocked,
        (_, Some(held @ EntryWait::Held { .. })) => held,
        (Blockers::OfSpace, _) => EntryWait::Blocked,
        (Blockers::None, seen) => unblocked_wait(seen, waits_for_update),
    }
}

/// What an entry without blockers waits for, from what the last pass
/// `seen` and whether its agent `waits_for_update`.
fn unblocked_wait(seen: Option<EntryWait>, waits_for_update: bool) -> EntryWait {
    match seen {
        Some(EntryWait::Blocked) => EntryWait::Next,
        Some(EntryWait::WaitsForUpdate) if !waits_for_update => EntryWait::Next,
        Some(wait) => wait,
        None if waits_for_update => EntryWait::WaitsForUpdate,
        None => EntryWait::Next,
    }
}

#[cfg(test)]
mod tests;
