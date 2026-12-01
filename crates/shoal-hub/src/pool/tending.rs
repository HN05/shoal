//! What a machine does about the pooled tasks it holds or claimed, and
//! which task it claims next: decisions over what the hub lists and what
//! the machine holds, without I/O.
use std::{collections::HashMap, time::Duration};

use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::pool::{Claimable, PoolEntry};
use shoal_schedule::{placement::snapshot::Capacity, priority::Priority};
use tokio::time::Instant;

use crate::{daemon::PooledStart, time::UnixTime};

/// What a machine does about one pooled task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tending {
    /// Take it out of the pool: its agent started here, or its space went.
    Unpool,
    /// Return its claim to the pool, holding it waiting here: this machine
    /// admits no new work, or never recorded the start it claimed, as after
    /// a crash.
    Unclaim,
    /// Remove this machine's record of it, which another machine claimed
    /// and records again.
    Retire,
    /// Remove what this machine made of it and record it waiting again: the
    /// hub returned its claim, as once the machine announced a sleep.
    Rewait,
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

/// What `me` does about `entry`, whose space this machine holds as `here`,
/// none without it or its removal record, with `priority` set on it, if
/// any; `admits` says whether it admits new work.
pub(super) fn tend(
    entry: &PoolEntry,
    me: &MemberId,
    (here, priority): (Option<PooledStart>, Option<Priority>),
    admits: bool,
) -> Tending {
    let claimer = entry.claim.as_ref().map(|claim| &claim.machine);
    if claimer == Some(me) {
        return claimed(entry, here, admits);
    }
    let holds = &entry.holder == me;
    match (claimer, here) {
        // The holder's record stands in for the start until a claim.
        (None, None | Some(PooledStart::Started | PooledStart::Removed)) if holds => {
            Tending::Unpool
        }
        (None, Some(PooledStart::Preparing)) if holds => Tending::Rewait,
        (None, Some(PooledStart::Waits)) if holds => match priority {
            Some(set) if priority != entry.task.priority => Tending::Reprioritize(set),
            _ => Tending::Nothing,
        },
        (Some(_), Some(PooledStart::Started | PooledStart::Removed))
            if holds && !entry.withdrawn =>
        {
            Tending::Withdraw
        }
        (Some(_), Some(PooledStart::Waits | PooledStart::Preparing)) => Tending::Retire,
        _ => Tending::Nothing,
    }
}

/// What the machine that claimed `entry` does about it, by where its start
/// stands there.
fn claimed(entry: &PoolEntry, here: Option<PooledStart>, admits: bool) -> Tending {
    match here {
        _ if entry.withdrawn => Tending::End,
        Some(PooledStart::Started | PooledStart::Removed) => Tending::Unpool,
        None => Tending::Unclaim,
        Some(_) if !admits => Tending::Unclaim,
        Some(_) => Tending::Nothing,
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
