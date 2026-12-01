//! What a machine does about the pooled tasks it holds or claimed, and
//! which task it claims next: decisions over what the hub lists and what
//! the machine holds, without I/O.
use std::{collections::HashMap, time::Duration};

use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::{Claimable, PoolEntry};
use shoal_schedule::{placement::snapshot::Capacity, priority::Priority};
use tokio::time::Instant;

use super::steps::Step;
use crate::{daemon::PooledStart, time::UnixTime};

/// What a machine does about one pooled task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tending {
    /// Take it out of the pool: its agent started here, or its space went.
    Unpool,
    /// Let its launch here, which waits for a claim, go at once: this
    /// machine's own claim of it stands.
    Release,
    /// Run the start this machine claimed and never recorded, as after a
    /// crash.
    Resume,
    /// Record that this machine recorded the space of the start it claimed.
    Recorded,
    /// Remove what this machine made of it, record it waiting again and
    /// return the claim: this machine admits no new work.
    Return,
    /// Remove what this machine made of it and record it waiting again: the
    /// hub returned its claim, as once the machine announced a sleep.
    Rewait,
    /// Remove this machine's record of it, which another machine claimed
    /// and records again.
    Retire,
    /// Keep it in the pool at the priority set on its space here now.
    Reprioritize(Priority),
    /// Tell the hub that this machine, its holder, removed it or cancelled
    /// its launch after another machine claimed it.
    Withdraw,
    /// End the copy this machine claimed, which its holder withdrew, and
    /// take it out of the pool.
    End,
    Nothing,
}

/// What a machine knows of a pooled start: where it stands here, none
/// without its space, the priority set on its space, if any, and the step
/// this machine recorded of it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Here {
    pub start: Option<PooledStart>,
    pub priority: Option<Priority>,
    pub step: Option<Step>,
}

/// What `me`, which `admits` new work or not, does about `entry`.
pub(super) fn tend(entry: &PoolEntry, me: &MemberId, here: Here, admits: bool) -> Tending {
    let claimer = entry.claim.as_ref().map(|claim| &claim.machine);
    if claimer == Some(me) {
        return claimed(entry, here, admits);
    }
    if &entry.holder == me {
        return held(entry, here);
    }
    // A copy of a start another machine holds and claims, as one this
    // machine gave back before the hub returned the claim.
    match here.start {
        Some(PooledStart::Waits | PooledStart::Preparing) => Tending::Retire,
        _ => Tending::Nothing,
    }
}

/// What the machine that claimed `entry` does about it.
fn claimed(entry: &PoolEntry, here: Here, admits: bool) -> Tending {
    if entry.withdrawn {
        return Tending::End;
    }
    if entry.ended {
        return Tending::Nothing;
    }
    match (here.step, here.start) {
        (Some(Step::Returning), _) => Tending::Return,
        (_, Some(PooledStart::Started)) => Tending::Unpool,
        (_, Some(_)) if !admits => Tending::Return,
        (_, Some(PooledStart::Waits)) => Tending::Release,
        // Someone removed the space it recorded.
        (Some(Step::Claimed), None) => Tending::Unpool,
        (_, None) => Tending::Resume,
        (Some(Step::Claimed), Some(PooledStart::Preparing)) => Tending::Nothing,
        (_, Some(PooledStart::Preparing)) => Tending::Recorded,
    }
}

/// What the holder of `entry`, which another machine or none claims, does
/// about it.
fn held(entry: &PoolEntry, here: Here) -> Tending {
    let claimed = entry.claim.is_some();
    match (claimed, here.step, here.start) {
        (_, Some(Step::Returning), _) => Tending::Rewait,
        (false, _, Some(PooledStart::Preparing)) => Tending::Rewait,
        // A claim the hub returned, as at a shutdown, before this machine
        // recorded its start.
        (false, Some(Step::Claiming), None) => Tending::Rewait,
        (false, _, Some(PooledStart::Waits)) => match here.priority {
            Some(set) if here.priority != entry.task.priority => Tending::Reprioritize(set),
            _ => Tending::Nothing,
        },
        // Removed or cancelled here.
        (false, _, None | Some(PooledStart::Started)) => Tending::Unpool,
        (true, _, Some(PooledStart::Waits | PooledStart::Preparing)) => Tending::Retire,
        (true, Some(Step::Retired), None) if entry.ended => Tending::Unpool,
        (true, Some(Step::Retired), None) => Tending::Nothing,
        (true, _, None | Some(PooledStart::Started)) if !entry.withdrawn => Tending::Withdraw,
        (true, _, _) => Tending::Nothing,
    }
}

/// How long a launch may wait for a claim while the pool does not list its
/// start, as when the hub never kept it, before it goes on here.
pub(super) const UNLISTED_FOR: Duration = Duration::from_secs(60);

/// The spaces among `placeholders`, each with when its launch was queued,
/// whose start the pool's `entries` have not listed for [`UNLISTED_FOR`]
/// by `now`.
pub(super) fn unlisted(
    placeholders: &[(SpaceId, UnixTime)],
    entries: &[PoolEntry],
    now: UnixTime,
) -> Vec<SpaceId> {
    let listed = |space: &SpaceId| entries.iter().any(|entry| &entry.task.space == space);
    (placeholders.iter())
        .filter(|(space, queued)| !listed(space) && *queued + UNLISTED_FOR <= now)
        .map(|(space, _)| space.clone())
        .collect()
}

/// Whether a machine of `room` claims a heavy start: it admits new work,
/// and its admission would start one beside the heavy work it has waiting.
pub(super) fn has_room(room: &Capacity) -> bool {
    admits(room) && room.heavy_free > room.heavy_waiting
}

/// Whether a machine of `room` admits new work.
pub(super) fn admits(room: &Capacity) -> bool {
    room.paused.is_none() && !room.away
}

/// The task among `claimable` to claim now: the highest priority, then the
/// longest queued, of those whose delay has passed since `seen` first saw
/// them.
pub(super) fn next_claim<'a>(
    claimable: &'a [Claimable],
    seen: &HashMap<SpaceId, Instant>,
    now: Instant,
) -> Option<&'a Claimable> {
    let due = |claimable: &&Claimable| {
        let first = seen.get(&claimable.task.space).copied().unwrap_or(now);
        now.saturating_duration_since(first) >= claimable.delay()
    };
    (claimable.iter().filter(due)).min_by(|a, b| {
        let key = |claimable: &Claimable| {
            let priority = claimable.task.priority.unwrap_or_default();
            (std::cmp::Reverse(priority), claimable.task.queued_at)
        };
        key(a).cmp(&key(b))
    })
}

/// How often a machine looks at the pool.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests;
