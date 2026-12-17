use std::collections::BTreeSet;

use shoal_daemon_base::shared_polls::{Failure, ItemShare, Latest};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::time::UnixTime;

#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    Read,
    Take(Latest),
    /// It reports the failure as its own lookup's while the next poller takes
    /// over.
    TakeFailure(Failure),
    Wait,
}

/// A poll comes within half an interval of its time, so polls that run at the
/// item's interval read it at each one.
pub fn turn(item: &ItemShare, now: UnixTime) -> Turn {
    if item.reads.refused || item.pollers.is_empty() {
        return Turn::Read;
    }
    let ranked = ranking(
        &item.url,
        &item.pollers,
        &item.followers,
        &item.reads.failed,
    );
    let base = match &item.reads.latest {
        Some(latest) => latest.received_at + item.interval,
        None => item.wanted_since,
    };
    let rank = ranked.iter().position(|poller| **poller == item.own);
    let early = item.interval / 2;
    let due = rank.is_some_and(|rank| now + early >= base + item.interval * rank as u32);
    if due {
        return Turn::Read;
    }
    match (&item.reads.failure, &item.reads.latest) {
        (Some(failure), _) => Turn::TakeFailure(failure.clone()),
        (None, Some(latest)) => Turn::Take(latest.clone()),
        (None, None) => Turn::Wait,
    }
}

/// A failed poller still ranks: a machine that missed another's failure, such
/// as one that joined after it, would wait on it, so each poller keeps a turn.
pub fn ranking<'a>(
    url: &str,
    pollers: &'a [MemberId],
    followers: &[MemberId],
    failed: &BTreeSet<MemberId>,
) -> Vec<&'a MemberId> {
    let mut ranked: Vec<&MemberId> = pollers.iter().collect();
    ranked.sort_by_cached_key(|poller| {
        (
            failed.contains(*poller),
            !followers.contains(poller),
            stable_hash(url, poller.as_str()),
            poller.as_str().to_owned(),
        )
    });
    ranked.dedup();
    ranked
}

/// Fixed here, never seeded per process, so every machine computes the same
/// ranking.
fn stable_hash(url: &str, machine: &str) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let bytes = (url.bytes()).chain([0]).chain(machine.bytes());
    bytes.fold(OFFSET, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
mod tests;
