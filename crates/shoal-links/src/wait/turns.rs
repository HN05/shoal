//! Whose turn it is to read an item that machines of a hub follow, which
//! every machine decides alike from what the hub told it, as
//! [shared polls](../../../../docs/design/links.md#shared-polls) describes.
use std::collections::BTreeSet;

use shoal_daemon_base::shared_polls::{Failure, ItemShare, Latest};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::time::UnixTime;

/// What a machine does about an item in a poll.
#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    /// It reads the item now.
    Read,
    /// It takes the item's latest whole read, its own or another machine's.
    Take(Latest),
    /// It takes the failure a read met since the latest whole read, which
    /// it reports as its own lookup's while the next poller takes over.
    TakeFailure(Failure),
    /// Another machine reads it, and no read came yet.
    Wait,
}

/// What the machine `item.own` does about `item` at `now`. The item's
/// poller, the first of [`ranking`], reads once the item's interval has
/// passed since its latest whole read; the k-th in rank reads k intervals
/// later without one. A poll comes within half an interval of its time, so
/// polls that run at the item's interval read it at each one. A machine
/// reads for itself when no machine polls the item's forge, or a read came
/// from another release.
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

/// The order `pollers` take the item at `url` in: those whose read
/// `failed` since the latest whole read last, those among `followers`
/// first, then by a hash of the URL and the machine that is the same on
/// every machine and release. A failed poller still ranks: a machine that
/// missed another's failure, such as one that joined after it, would wait
/// on it, so each poller keeps a turn.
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

/// FNV-1a over `url`, a zero byte and `machine`: fixed here, never seeded
/// per process, so every machine computes the same ranking.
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
