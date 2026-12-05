//! This machine's part in the polls a hub's machines share, as
//! [shared polls](../../../../docs/design/links.md#shared-polls) describes:
//! what it announces, which items it reads in a background poll, and the
//! reads it shares and makes for the other machines.
use std::collections::HashMap;

use futures_util::{StreamExt, stream};
use shoal_forge::{transport::limits::rate_limited, updates::Snapshot};
use shoal_forge_types::items::reference::ItemRef;
use shoal_protocol::{
    hub::polls::{Follow, ReadOutcome},
    time::UnixTime,
};
use tokio::time::Instant;

use super::{
    poll::POLL_INTERVAL,
    reads::Lookup,
    turns::{Turn, turn},
};
use crate::Links;
use shoal_daemon_base::{
    log,
    shared_polls::{Latest, Unsent},
};

/// How many items a machine reads at once for the other machines.
const READ_FOR_OTHERS_AT_ONCE: usize = 4;

/// What a background poll does about a space's items: those it reads, and
/// the reads it takes of the others.
#[derive(Default)]
pub struct Turns {
    pub read: Vec<Lookup>,
    /// The observation of each read it takes.
    pub taken: Vec<(String, Snapshot)>,
    /// When each taken read began by this machine's clock, by its item's
    /// URL.
    pub began: HashMap<String, UnixTime>,
}

impl Links {
    /// Announce the forge hosts this machine polls items on for the other
    /// machines at `now`, and return them.
    pub fn announce_polled_hosts(&self, now: UnixTime) -> Vec<String> {
        let hosts = self.forges.user_account().polled_hosts(now);
        self.shared_polls.announce_hosts(hosts.clone());
        hosts
    }

    /// Announce that this machine's spaces follow `follows`.
    pub fn announce_follows(&self, follows: Vec<Follow>) {
        self.shared_polls.announce_follows(follows);
    }

    /// What a background poll at `now` does about `lookups`: it reads those
    /// whose turn is this machine's, and takes the latest read of the
    /// others: the failure a read met since the latest whole read, or else
    /// that whole read. It leaves out an item another machine reads that no
    /// read of came yet.
    pub fn take_turns(&self, lookups: Vec<Lookup>, now: UnixTime) -> Turns {
        let mut turns = Turns::default();
        for lookup in lookups {
            let item = self.shared_polls.item(&follow(&lookup.item), now);
            match item.map(|item| turn(&item, now)) {
                None | Some(Turn::Read) => turns.read.push(lookup),
                Some(Turn::Take(latest)) => match taken_snapshot(latest) {
                    Some((snapshot, began)) => {
                        let url = lookup.item.to_string();
                        turns.began.insert(url.clone(), began);
                        turns.taken.push((url, snapshot));
                    }
                    None => turns.read.push(lookup),
                },
                Some(Turn::TakeFailure(failure)) => {
                    let url = lookup.item.to_string();
                    let snapshot = Snapshot::failed_elsewhere(lookup.item.kind(), failure.errors);
                    turns.began.insert(url.clone(), failure.read_at);
                    turns.taken.push((url, snapshot));
                }
                Some(Turn::Wait) => {}
            }
        }
        turns
    }

    /// Read the items other machines follow on `hosts`, which this machine
    /// polls for them, whose turn is this machine's at `now`. Each read
    /// shares itself; a failed one shares its failure.
    pub async fn poll_for_others(&self, hosts: &[String], now: UnixTime) {
        let due = (self.shared_polls.followed_elsewhere(hosts).into_iter())
            .filter(|follow| {
                let item = self.shared_polls.item(follow, now);
                item.is_some_and(|item| turn(&item, now) == Turn::Read)
            })
            .filter_map(|follow| ItemRef::parse_kind(follow.kind, &follow.url).ok())
            .map(Lookup::from);
        let reads = stream::iter(due)
            .map(|lookup| async move {
                let read = self.item_activity(vec![lookup], &Default::default()).await;
                // A rate limit withdraws this machine as the forge's poller
                // with the next poll's announcement.
                if let Err(error) = read.as_ref()
                    && rate_limited(error).is_none()
                {
                    log!("could not read an item for another machine: {error:#}");
                }
            })
            .buffer_unordered(READ_FOR_OTHERS_AT_ONCE);
        reads.collect::<()>().await;
    }

    /// Share `snapshot`, the activity of `item` from a read that began at
    /// `began`, with the machines that follow it or poll its forge.
    pub(super) fn share_read(&self, item: &ItemRef, snapshot: &Snapshot, began: Instant) {
        let read = Unsent::new(item.to_string(), shared_outcome(snapshot), began);
        self.shared_polls.share(read, UnixTime::now());
    }
}

/// What this machine announces of `item`'s follow: the poll's interval,
/// since every follower polls alike.
pub fn follow(item: &ItemRef) -> Follow {
    Follow {
        url: item.to_string(),
        kind: item.kind(),
        host: item.repository().host.to_ascii_lowercase(),
        interval_seconds: POLL_INTERVAL.as_secs(),
    }
}

/// What a read that found `snapshot` shares: the whole item, or the
/// failures of the sources it could not read.
fn shared_outcome(snapshot: &Snapshot) -> ReadOutcome {
    let whole = !snapshot.unread() && snapshot.errors().next().is_none();
    let encoded = whole.then(|| serde_json::to_value(snapshot).ok()).flatten();
    match encoded {
        Some(snapshot_json) => ReadOutcome::Read {
            snapshot: snapshot_json,
            state: snapshot.state(),
        },
        None => ReadOutcome::Failed {
            errors: (snapshot.errors())
                .map(|(source, error)| (source.to_owned(), error.to_owned()))
                .collect(),
        },
    }
}

/// The snapshot `latest` holds, with when its read began by this machine's
/// clock.
fn taken_snapshot(latest: Latest) -> Option<(Snapshot, UnixTime)> {
    let snapshot: Snapshot = serde_json::from_value(latest.snapshot).ok()?;
    Some((snapshot.with_state(latest.state), latest.read_at))
}

#[cfg(test)]
mod tests;
