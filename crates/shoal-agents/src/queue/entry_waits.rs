//! What each waiting entry waits for, as the queue lists it: what the last
//! admission pass saw, brought up to date with the entry's blockers.
use std::collections::HashMap;

use shoal_ids::queue_entry_ids::QueueEntryId;

use super::waits::WaitReason;
use crate::model::{EntryWait, HeldBy};

/// What each entry a pass saw wait waited for, from the `reasons` the pass
/// names and what held back the entries it `held`.
pub fn seen_waits(
    reasons: &HashMap<QueueEntryId, WaitReason>,
    held: &HashMap<QueueEntryId, HeldBy>,
) -> HashMap<QueueEntryId, EntryWait> {
    (reasons.iter())
        .map(|(id, reason)| (id.clone(), seen_wait(*reason, held.get(id))))
        .collect()
}

/// What an entry that `reason` held back at a pass waited for, `held` being
/// what the pass named for it.
fn seen_wait(reason: WaitReason, held: Option<&HeldBy>) -> EntryWait {
    let held_by = match (reason, held) {
        (WaitReason::Blocked, _) => return EntryWait::Blocked,
        (WaitReason::Update, _) => return EntryWait::WaitsForUpdate,
        (WaitReason::Recovery, _) => HeldBy::Recovery,
        (_, Some(held)) => held.clone(),
        (_, None) => return EntryWait::Next,
    };
    EntryWait::Held { held_by }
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
