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
    model::Space,
    time::UnixTime,
};
use tokio::time::Instant;

use super::{
    background::pass::Pass,
    poll::POLL_INTERVAL,
    reads::Lookup,
    turns::{Turn, turn},
};
use crate::Links;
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
    /// The observation of each read it takes onto the background baseline.
    pub baseline: Vec<(String, Snapshot)>,
    /// The observation of each read it takes onto the space's cursor.
    pub cursor: Vec<(String, Snapshot)>,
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

    /// What a background poll of `space` does about `lookups`: it
    /// reads those whose turn is this machine's, and takes the latest read
    /// of the others: the failure a read met since the latest whole read,
    /// or else that whole read. It leaves out an item another machine reads
    /// that no read of came yet, and one whose latest read began before the
    /// space last recorded the item.
    pub(super) fn take_turns(&self, space: &SpaceId, lookups: Vec<Lookup>, pass: &Pass) -> Turns {
        let mut turns = Turns::default();
        for lookup in lookups {
            let decision = pass.turn(&lookup.item, || {
                let now = UnixTime::now();
                let item = self.shared_polls.item(&follow(&lookup.item), now);
                item.map_or(Turn::Read, |item| turn(&item, now))
            });
            let taken = match decision {
                Turn::Read => {
                    turns.read.push(lookup);
                    continue;
                }
                Turn::Wait => continue,
                Turn::Take(latest) => match Taken::whole(latest) {
                    Some(taken) => taken,
                    None => {
                        turns.read.push(lookup);
                        continue;
                    }
                },
                Turn::TakeFailure(failure) => Taken::failure(lookup.item.kind(), failure),
            };
            let url = lookup.item.to_string();
            let new_on = |record| self.observed.began_since(space, &url, record, taken.began);
            let records = (new_on(Record::Baseline), new_on(Record::Cursor));
            turns.take(url, taken, records);
        }
        turns
    }

    /// Read the items other machines follow on `hosts`, which this machine
    /// polls for them, whose turn is this machine's at `now`. Each read
    /// shares itself; a failed one shares its failure.
    pub(super) async fn poll_for_others(&self, hosts: &[String], now: UnixTime, pass: &Pass) {
        let due = (self.shared_polls.followed_elsewhere(hosts).into_iter())
            .filter(|follow| {
                let item = self.shared_polls.item(follow, now);
                item.is_some_and(|item| turn(&item, now) == Turn::Read)
            })
            .filter_map(|follow| ItemRef::parse_kind(follow.kind, &follow.url).ok())
            .map(Lookup::from);
        let reads = stream::iter(due)
            .map(|lookup| async move {
                let (_, read) = pass.activity(self, vec![lookup]).await;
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

#[derive(serde::Serialize, serde::Deserialize)]
struct Shared<T> {
    #[serde(flatten)]
    snapshot: T,
    local_head_branch: Option<shoal_refs::BranchName>,
}

/// What a read that found `snapshot` shares: the whole item, or the
/// failures of the sources it could not read.
fn shared_outcome(snapshot: &Snapshot) -> ReadOutcome {
    let whole = !snapshot.unread() && snapshot.errors().next().is_none();
    let encoded = whole
        .then(|| {
            serde_json::to_value(Shared {
                snapshot,
                local_head_branch: snapshot.local_head_branch.clone(),
            })
            .ok()
        })
        .flatten();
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
    /// Take `taken` onto the baseline and the cursor, as `on` says it is
    /// new to each.
    fn take(&mut self, url: String, taken: Taken, on: (bool, bool)) {
        let (baseline, cursor) = on;
        if baseline || cursor {
            self.began.insert(url.clone(), taken.began);
        }
        if baseline {
            self.baseline.push((url.clone(), taken.snapshot.clone()));
        }
        if cursor {
            self.cursor.push((url, taken.snapshot));
        }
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
        let Shared {
            mut snapshot,
            local_head_branch,
        }: Shared<Snapshot> = serde_json::from_value(latest.snapshot).ok()?;
        snapshot.local_head_branch = local_head_branch;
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

/// What a space records an item's reads on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Record {
    /// Its watch cursor, which watches and background polls record on.
    Cursor,
    /// The background poll's baseline.
    Baseline,
}

/// When each space last recorded each item it follows on each record. A
/// space takes a read onto a record only when it began since: a read it
/// recorded, which may come again, as when a link reopens, began before it
/// recorded it, and observing one read twice would confirm what only that
/// read saw, such as a passing merge conflict.
pub struct Observed {
    /// When this daemon started: a read that began before may be one its
    /// previous run recorded.
    since: UnixTime,
    noted: Mutex<HashMap<(SpaceId, String, Record), UnixTime>>,
}

impl Default for Observed {
    fn default() -> Self {
        Self {
            since: UnixTime::now(),
            noted: Mutex::default(),
        }
    }
}

impl Observed {
    /// Note that `space` records its observations of the items at `urls`
    /// on `record`, as of `at`, after every read they came from began.
    pub fn note<'a>(
        &self,
        space: &SpaceId,
        record: Record,
        urls: impl Iterator<Item = &'a String>,
        at: UnixTime,
    ) {
        let mut noted = self.lock();
        for url in urls {
            let key = (space.to_owned(), url.clone(), record);
            let at_least = noted.entry(key).or_insert(at);
            *at_least = (*at_least).max(at);
        }
    }

    /// Whether a read of the item at `url` that began at `began` began
    /// after `space` last recorded the item on `record`, and after this
    /// daemon started.
    fn began_since(&self, space: &SpaceId, url: &str, record: Record, began: UnixTime) -> bool {
        let key = (space.to_owned(), url.to_owned(), record);
        let noted = self.lock().get(&key).copied();
        began > noted.map_or(self.since, |noted| noted.max(self.since))
    }

    /// Which of `urls` `space` recorded on `record` since the read of each
    /// began, as `began` gives it, or before this daemon started: their
    /// observations would observe a read twice, or one older than the
    /// record holds.
    pub(super) fn recorded_since<'a>(
        &self,
        space: &SpaceId,
        record: Record,
        urls: impl Iterator<Item = &'a String>,
        began: impl Fn(&String) -> UnixTime,
    ) -> Vec<String> {
        urls.filter(|url| !self.began_since(space, url, record, began(url)))
            .cloned()
            .collect()
    }

    /// Forget what the spaces other than `spaces` recorded. A present space
    /// keeps what it recorded of every item, even one its polls leave out
    /// for a while, since the item's records stay.
    pub fn keep_spaces(&self, spaces: &[Space]) {
        let kept = |taker: &SpaceId| spaces.iter().any(|space| space.id == *taker);
        (self.lock()).retain(|(taker, _, _), _| kept(taker));
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(SpaceId, String, Record), UnixTime>> {
        (self.noted.lock()).unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests;
