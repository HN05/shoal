use std::collections::HashMap;

use shoal_ids::queue_entry_ids::QueueEntryId;

use super::waits::WaitReason;
use crate::model::{EntryWait, HeldBy, HoldCause};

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

fn explains(cause: &HoldCause, held: &HeldBy) -> bool {
    let memory = matches!(
        held,
        HeldBy::Memory { .. }
            | HeldBy::Booked { .. }
            | HeldBy::BehindBooking { .. }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blockers {
    None,
    OfSpace,
    OfEntry,
}

impl Blockers {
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

/// A hold the pass named stands while its space stays blocked, since the pass
/// admits a woken restore whatever blocks its space. An entry no pass saw yet
/// waits for an update where its agent sleeps.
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
