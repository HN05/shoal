//! What a machine does about the pooled tasks it holds or claimed, and
//! which task it claims next: decisions over what the hub lists and what
//! the machine holds, without I/O.
use std::{collections::HashMap, time::Duration};

use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::{Claimable, PoolEntry};
use shoal_schedule::{placement::snapshot::Capacity, priority::Priority};
use tokio::time::Instant;

use crate::daemon::PooledStart;

/// What a machine does about one pooled task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tending {
    /// Take it out of the pool: its agent started here, or its space went.
    Unpool,
    /// Return its claim to the pool: this machine admits no new work.
    Unclaim,
    /// Remove this machine's record of it, which another machine claimed
    /// and records again.
    Retire,
    /// Remove what this machine made of it and record it waiting again: the
    /// hub returned its claim, as once the machine announced a sleep.
    Rewait,
    /// Keep it in the pool at the priority its space has here now.
    Reprioritize(Priority),
    Nothing,
}

/// What `me` does about `entry`, whose space this machine holds as `here`
/// at `priority`, none without it; `admits` says whether it admits new
/// work.
pub(super) fn tend(
    entry: &PoolEntry,
    me: &MemberId,
    (here, priority): (Option<PooledStart>, Option<Priority>),
    admits: bool,
) -> Tending {
    let claimer = entry.claim.as_ref().map(|claim| &claim.machine);
    let mine = claimer == Some(me);
    let holds = claimer.is_none() && &entry.holder == me;
    match (mine, here) {
        (true, None | Some(PooledStart::Started)) => Tending::Unpool,
        (true, Some(_)) if !admits => Tending::Unclaim,
        (true, Some(_)) => Tending::Nothing,
        // The holder's record stands in for the start until a claim.
        (false, None | Some(PooledStart::Started)) if holds => Tending::Unpool,
        (false, Some(PooledStart::Preparing)) if holds => Tending::Rewait,
        (false, Some(PooledStart::Waits)) if holds && priority != entry.task.priority => {
            priority.map_or(Tending::Nothing, Tending::Reprioritize)
        }
        (false, Some(_)) if claimer.is_some() => Tending::Retire,
        (false, _) => Tending::Nothing,
    }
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
