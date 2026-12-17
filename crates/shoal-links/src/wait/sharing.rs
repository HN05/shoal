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

const READ_FOR_OTHERS_AT_ONCE: usize = 4;

#[derive(Default)]
pub struct Turns {
    pub read: Vec<Lookup>,
    pub baseline: Vec<(String, Snapshot)>,
    pub cursor: Vec<(String, Snapshot)>,
    pub began: HashMap<String, UnixTime>,
}

impl Links {
    pub fn announce_polled_hosts(&self, now: UnixTime) -> Vec<String> {
        let hosts = self.forges.user_account().polled_hosts(now);
        self.shared_polls.announce_hosts(hosts.clone());
        hosts
    }

    pub fn announce_follows(&self, follows: Vec<Follow>) {
        self.shared_polls.announce_follows(follows);
    }

    /// Leaves out an item another machine reads that no read of came yet,
    /// and one whose latest read began before the space last recorded the
    /// item.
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

    pub(super) fn share_read(&self, item: &ItemRef, snapshot: &Snapshot, began: Instant) {
        let read = Unsent::new(item.to_string(), shared_outcome(snapshot), began);
        self.shared_polls.share(read, UnixTime::now());
    }
}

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

struct Taken {
    snapshot: Snapshot,
    began: UnixTime,
}

impl Taken {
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

    fn failure(kind: LinkKind, failure: Failure) -> Self {
        Self {
            snapshot: Snapshot::failed_elsewhere(kind, failure.errors),
            began: failure.read_at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Record {
    Cursor,
    Baseline,
}

/// A space takes a read onto a record only when it began since: a read it
/// recorded, which may come again, as when a link reopens, began before it
/// recorded it, and observing one read twice would confirm what only that
/// read saw, such as a passing merge conflict.
pub struct Observed {
    /// A read that began before may be one the previous run recorded.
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

    fn began_since(&self, space: &SpaceId, url: &str, record: Record, began: UnixTime) -> bool {
        let key = (space.to_owned(), url.to_owned(), record);
        let noted = self.lock().get(&key).copied();
        began > noted.map_or(self.since, |noted| noted.max(self.since))
    }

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

    /// A present space keeps what it recorded of every item, even one its
    /// polls leave out for a while, since the item's records stay.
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
