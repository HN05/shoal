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
        (WaitReason::Update, _) => return EntryWait::WaitsForUpdate,
        (WaitReason::Recovery, _) => HeldBy::Recovery,
        (_, Some(held)) => held.clone(),
        (_, None) => return EntryWait::Next,
    };
    let machine = held_machine.filter(|cause| explains(cause, &held_by));
    EntryWait::Held {
        machine: machine.cloned(),
        held_by,
    }
}

/// Whether the machine's hold `cause` is what `held` an entry back: memory
/// holds what waits for memory or for builds that do, disk what waits for
/// disk, a missing reading all of those, and each what waits for healthy
/// readings after a stop. Critical memory or disk holds each entry as a
/// missing reading does, so either explains that hold too.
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
        HoldCause::Memory { .. } => memory || matches!(held, HeldBy::Reading | HeldBy::Recovery),
        HoldCause::Disk { .. } => {
            matches!(held, HeldBy::Disk | HeldBy::Reading | HeldBy::Recovery)
        }
        HoldCause::Reading => {
            memory || matches!(held, HeldBy::Disk | HeldBy::Reading | HeldBy::Recovery)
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
                    machine: Some(HoldCause::Memory { .. }),
                    ..
                }
            )
        })
        .count()
}

/// What a waiting entry waits for as the queue lists it: its `blockers`
/// while any remain, else what the last pass `seen` it wait for. A start
/// is next once what the pass saw no longer holds: its blockers cleared, or
/// its agent no longer `waits_for_update`, being no longer asleep. An entry
/// no pass saw yet waits for an update where its agent sleeps, and is
/// otherwise next.
pub fn listed_wait(blocked: bool, seen: Option<EntryWait>, waits_for_update: bool) -> EntryWait {
    if blocked {
        return EntryWait::Blocked;
    }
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
