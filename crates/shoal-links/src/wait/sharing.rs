//! This machine's part in the polls a hub's machines share, as
//! [shared polls](../../../../docs/design/links.md#shared-polls) describes:
//! what it announces, which items it reads in a background poll, and the
//! reads it shares and makes for the other machines.
use std::{collections::HashMap, sync::Mutex};

use futures_util::{StreamExt, stream};
use shoal_forge::{transport::limits::rate_limited, updates::Snapshot};
use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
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
use crate::{Links, space::LinkSpace};
use shoal_daemon_base::{
    log,
    shared_polls::{Failure, Latest, Unsent},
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

    /// What a background poll of `space` at `now` does about `lookups`: it
    /// reads those whose turn is this machine's, and takes the latest read
    /// of the others: the failure a read met since the latest whole read,
    /// or else that whole read. It leaves out an item another machine reads
    /// that no read of came yet, and one whose latest read began before the
    /// space last recorded the item.
    pub fn take_turns(&self, space: &SpaceId, lookups: Vec<Lookup>, now: UnixTime) -> Turns {
        let urls: Vec<String> = lookups
            .iter()
            .map(|lookup| lookup.item.to_string())
            .collect();
        self.observed.keep(space, &urls);
        let mut turns = Turns::default();
        for lookup in lookups {
            let item = self.shared_polls.item(&follow(&lookup.item), now);
            let taken = match item.map(|item| turn(&item, now)) {
                None | Some(Turn::Read) => {
                    turns.read.push(lookup);
                    continue;
                }
                Some(Turn::Wait) => continue,
                Some(Turn::Take(latest)) => match Taken::whole(latest) {
                    Some(taken) => taken,
                    None => {
                        turns.read.push(lookup);
                        continue;
                    }
                },
                Some(Turn::TakeFailure(failure)) => Taken::failure(lookup.item.kind(), failure),
            };
            let url = lookup.item.to_string();
            if self.observed.began_since(space, &url, taken.began) {
                turns.take(url, taken);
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

impl Turns {
    fn take(&mut self, url: String, taken: Taken) {
        self.began.insert(url.clone(), taken.began);
        self.taken.push((url, taken.snapshot));
    }
}

/// A read a space takes: the snapshot the space observes, and when the
/// read began by this machine's clock.
struct Taken {
    snapshot: Snapshot,
    began: UnixTime,
}

impl Taken {
    /// The snapshot `latest` holds; none when this release cannot read it.
    fn whole(latest: Latest) -> Option<Self> {
        let snapshot: Snapshot = serde_json::from_value(latest.snapshot).ok()?;
        Some(Self {
            snapshot: snapshot.with_state(latest.state),
            began: latest.read_at,
        })
    }

    /// The failed lookup of the `kind` item that `failure` reports.
    fn failure(kind: LinkKind, failure: Failure) -> Self {
        Self {
            snapshot: Snapshot::failed_elsewhere(kind, failure.errors),
            began: failure.read_at,
        }
    }
}

/// When each space last recorded each item it follows. A space takes only
/// a read that began since: a read it recorded, which may come again, as
/// when a link reopens, began before it recorded it, and observing one
/// read twice would confirm what only that read saw, such as a passing
/// merge conflict.
#[derive(Default)]
pub struct Observed(Mutex<HashMap<(SpaceId, String), UnixTime>>);

impl Observed {
    /// Note that `space` records its observations of the items at `urls`,
    /// as of `at`, after every read they came from began.
    pub fn note<'a>(&self, space: &SpaceId, urls: impl Iterator<Item = &'a String>, at: UnixTime) {
        let mut observed = self.lock();
        for url in urls {
            let noted = observed
                .entry((space.to_owned(), url.clone()))
                .or_insert(at);
            *noted = (*noted).max(at);
        }
    }

    /// Whether a read of the item at `url` that began at `began` began
    /// after `space` last recorded the item.
    fn began_since(&self, space: &SpaceId, url: &str, began: UnixTime) -> bool {
        let key = (space.to_owned(), url.to_owned());
        self.lock().get(&key).is_none_or(|noted| began > *noted)
    }

    /// Forget what `space` recorded of the items other than `urls`.
    fn keep(&self, space: &SpaceId, urls: &[String]) {
        (self.lock()).retain(|(taker, url), _| taker != space || urls.contains(url));
    }

    /// Forget what the spaces other than `spaces` recorded.
    pub fn keep_spaces(&self, spaces: &[LinkSpace]) {
        let kept = |taker: &SpaceId| spaces.iter().any(|space| space.id == *taker);
        (self.lock()).retain(|(taker, _), _| kept(taker));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(SpaceId, String), UnixTime>> {
        (self.0.lock()).unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests;
