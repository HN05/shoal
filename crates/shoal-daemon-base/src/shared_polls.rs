use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Mutex,
    time::Duration,
};

use shoal_forge_types::updates::SnapshotState;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::polls::{
        Follow, GateAnnouncement, MachinePolls, PollNews, PollsReport, ReadOutcome, SharedRead,
    },
    time::UnixTime,
};
use tokio::{
    sync::{broadcast, watch},
    time::Instant,
};

pub const RELEASE: &str = env!("CARGO_PKG_VERSION");

/// A read dropped past these only makes the other machines wait for the next.
const QUEUED_READS: usize = 256;

pub struct SharedPolls {
    polls: Mutex<Polls>,
    announced: watch::Sender<PollsReport>,
    shared: broadcast::Sender<Unsent>,
}

impl Default for SharedPolls {
    fn default() -> Self {
        Self {
            polls: Mutex::default(),
            announced: watch::Sender::new(PollsReport::default()),
            shared: broadcast::Sender::new(QUEUED_READS),
        }
    }
}

#[derive(Default)]
struct Polls {
    joined: Option<Joined>,
    /// Outlives the hub's link, so a read that began before the newest and
    /// arrives once the link opens again is ignored.
    newest: HashMap<String, UnixTime>,
    /// Outlives the link, so that a machine cut off knows how many others may
    /// wait to drive a queue.
    last_heard: Option<(MemberId, Vec<MachinePolls>)>,
}

#[derive(Debug, Clone)]
pub struct Unsent {
    url: String,
    outcome: ReadOutcome,
    began: Instant,
}

impl Unsent {
    pub fn new(url: String, outcome: ReadOutcome, began: Instant) -> Self {
        Self {
            url,
            outcome,
            began,
        }
    }

    pub fn aged(&self) -> SharedRead {
        let age = self.began.elapsed().as_millis();
        SharedRead {
            url: self.url.clone(),
            version: RELEASE.to_owned(),
            age_millis: u64::try_from(age).unwrap_or(u64::MAX),
            outcome: self.outcome.clone(),
        }
    }
}

struct Joined {
    own: MemberId,
    roster: Vec<MachinePolls>,
    heard: bool,
    reads: HashMap<String, ItemReads>,
    wanted: HashMap<String, UnixTime>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemReads {
    pub latest: Option<Latest>,
    pub failed: BTreeSet<MemberId>,
    pub failure: Option<Failure>,
    pub refused: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    /// By this machine's clock.
    pub read_at: UnixTime,
    pub errors: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Latest {
    pub received_at: UnixTime,
    /// By this machine's clock.
    pub read_at: UnixTime,
    pub machine: MemberId,
    pub snapshot: serde_json::Value,
    pub state: Option<SnapshotState>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QueueDrivers {
    pub own: MemberId,
    pub drivers: Vec<MemberId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemShare {
    pub own: MemberId,
    pub url: String,
    pub interval: Duration,
    pub followers: Vec<MemberId>,
    pub pollers: Vec<MemberId>,
    pub reads: ItemReads,
    pub wanted_since: UnixTime,
}

impl SharedPolls {
    pub fn join(&self, own: MemberId) {
        self.lock().joined = Some(Joined {
            own,
            roster: Vec::new(),
            heard: false,
            reads: HashMap::new(),
            wanted: HashMap::new(),
        });
    }

    pub fn leave(&self) {
        self.lock().joined = None;
    }

    pub fn take(&self, news: PollNews, now: UnixTime) {
        let mut polls = self.lock();
        let Polls {
            joined,
            newest,
            last_heard,
        } = &mut *polls;
        let Some(joined) = joined.as_mut() else {
            return;
        };
        match news {
            PollNews::Roster(roster) => {
                *last_heard = Some((joined.own.clone(), roster.clone()));
                joined.take_roster(roster);
            }
            PollNews::Read { machine, read } => {
                joined.take_read(machine, read, now, newest);
            }
        }
    }

    pub fn announcements(&self) -> watch::Receiver<PollsReport> {
        self.announced.subscribe()
    }

    pub fn reads_to_share(&self) -> broadcast::Receiver<Unsent> {
        self.shared.subscribe()
    }

    pub fn announce_hosts(&self, mut hosts: Vec<String>) {
        hosts.sort();
        hosts.dedup();
        self.announced.send_if_modified(|report| {
            let changed = report.hosts != hosts;
            report.hosts = hosts;
            changed
        });
    }

    pub fn announce_queues(&self, mut queues: Vec<String>) {
        queues.sort();
        queues.dedup();
        self.announced.send_if_modified(|report| {
            let changed = report.queues != queues;
            report.queues = queues;
            changed
        });
    }

    pub fn announce_gates(&self, mut gates: Option<GateAnnouncement>) {
        if let Some(gates) = &mut gates {
            (gates.verdicts).sort_by(|a, b| (&a.pr, &a.head).cmp(&(&b.pr, &b.head)));
            gates.unread.sort();
        }
        self.announced.send_if_modified(|report| {
            let changed = report.gates != gates;
            report.gates = gates;
            changed
        });
    }

    pub fn own_gates(&self) -> Option<GateAnnouncement> {
        self.announced.borrow().gates.clone()
    }

    pub fn heard_gates(&self) -> Option<Vec<Option<GateAnnouncement>>> {
        let announced = self.announced.borrow().clone();
        let state = self.lock();
        let joined = state.joined.as_ref().filter(|joined| joined.heard)?;
        let machines = joined.machines(&announced).into_iter();
        Some(machines.map(|polls| polls.report.gates).collect())
    }

    pub fn queue_drivers(&self, repository: &str) -> Option<QueueDrivers> {
        let announced = self.announced.borrow().clone();
        let state = self.lock();
        let joined = state.joined.as_ref().filter(|joined| joined.heard)?;
        let drivers = (joined.machines(&announced).into_iter())
            .filter(|polls| polls.report.queues.iter().any(|queue| queue == repository))
            .map(|polls| polls.machine)
            .collect();
        Some(QueueDrivers {
            own: joined.own.clone(),
            drivers,
        })
    }

    pub fn others_last_heard(&self, repository: &str) -> usize {
        let state = self.lock();
        let Some((own, roster)) = &state.last_heard else {
            return 0;
        };
        (roster.iter())
            .filter(|polls| polls.machine != *own)
            .filter(|polls| polls.report.queues.iter().any(|queue| queue == repository))
            .count()
    }

    pub fn announce_follows(&self, mut follows: Vec<Follow>) {
        follows.sort_by(|a, b| a.url.cmp(&b.url));
        follows.dedup_by(|a, b| {
            let same = a.url == b.url;
            if same {
                b.interval_seconds = b.interval_seconds.min(a.interval_seconds);
            }
            same
        });
        let followed = |url: &String| follows.iter().any(|follow| &follow.url == url);
        self.lock().newest.retain(|url, _| followed(url));
        self.announced.send_if_modified(|report| {
            let changed = report.follows != follows;
            report.follows = follows;
            changed
        });
    }

    pub fn share(&self, unsent: Unsent, now: UnixTime) {
        let read = unsent.aged();
        let mut polls = self.lock();
        let Polls { joined, newest, .. } = &mut *polls;
        let Some(joined) = joined.as_mut() else {
            if matches!(read.outcome, ReadOutcome::Read { .. }) {
                note_newest(newest, &read.url, read.began(now));
            }
            return;
        };
        let own = joined.own.clone();
        joined.take_read(own, read, now, newest);
        // Without a link to send it, a read only goes unshared.
        let _ = self.shared.send(unsent);
    }

    pub fn item(&self, follow: &Follow, now: UnixTime) -> Option<ItemShare> {
        let announced = self.announced.borrow().clone();
        let mut state = self.lock();
        let joined = state.joined.as_mut()?;
        let reads = (joined.reads.get(&follow.url).cloned()).unwrap_or_default();
        let wanted_since = match reads.latest {
            Some(_) => now,
            None => *(joined.wanted).entry(follow.url.clone()).or_insert(now),
        };
        let machines = joined.machines(&announced);
        let wants = |polls: &MachinePolls| {
            (polls.report.follows.iter())
                .find(|followed| followed.url == follow.url)
                .map(|followed| followed.interval_seconds)
        };
        let interval = (machines.iter().filter_map(wants))
            .chain([follow.interval_seconds])
            .min()
            .unwrap_or(follow.interval_seconds);
        let followers = (machines.iter())
            .filter(|polls| wants(polls).is_some())
            .map(|polls| polls.machine.clone())
            .collect();
        let pollers = (machines.iter())
            .filter(|polls| polls.report.hosts.contains(&follow.host))
            .map(|polls| polls.machine.clone())
            .collect();
        Some(ItemShare {
            own: joined.own.clone(),
            url: follow.url.clone(),
            interval: Duration::from_secs(interval),
            followers,
            pollers,
            reads,
            wanted_since,
        })
    }

    pub fn followed_elsewhere(&self, hosts: &[String]) -> Vec<Follow> {
        let announced = self.announced.borrow().clone();
        let state = self.lock();
        let Some(joined) = state.joined.as_ref() else {
            return Vec::new();
        };
        let own = |url: &str| announced.follows.iter().any(|follow| follow.url == url);
        let mut follows: Vec<Follow> = (joined.roster.iter())
            .filter(|polls| polls.machine != joined.own)
            .flat_map(|polls| polls.report.follows.iter())
            .filter(|follow| hosts.contains(&follow.host) && !own(&follow.url))
            .cloned()
            .collect();
        follows
            .sort_by(|a, b| (a.url.cmp(&b.url)).then(a.interval_seconds.cmp(&b.interval_seconds)));
        follows.dedup_by(|a, b| a.url == b.url);
        follows
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Polls> {
        self.polls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Joined {
    fn machines(&self, announced: &PollsReport) -> Vec<MachinePolls> {
        let others = (self.roster.iter()).filter(|polls| polls.machine != self.own);
        let own = MachinePolls {
            machine: self.own.clone(),
            report: announced.clone(),
        };
        others.cloned().chain([own]).collect()
    }

    fn take_roster(&mut self, roster: Vec<MachinePolls>) {
        let followed: BTreeSet<&str> = (roster.iter())
            .flat_map(|polls| polls.report.follows.iter())
            .map(|follow| follow.url.as_str())
            .collect();
        self.reads.retain(|url, _| followed.contains(url.as_str()));
        self.wanted.retain(|url, _| followed.contains(url.as_str()));
        self.roster = roster;
        self.heard = true;
    }

    /// A read that began before the item's `newest` whole read tells nothing
    /// newer, as when two machines' reads cross on their way here.
    fn take_read(
        &mut self,
        machine: MemberId,
        read: SharedRead,
        now: UnixTime,
        newest: &mut HashMap<String, UnixTime>,
    ) {
        let reads = self.reads.entry(read.url.clone()).or_default();
        if read.version != RELEASE {
            reads.refused = true;
            return;
        }
        let read_at = read.began(now);
        let latest = reads.latest.as_ref().map(|latest| latest.read_at);
        if (latest.into_iter().chain(newest.get(&read.url).copied())).any(|began| read_at < began) {
            return;
        }
        match read.outcome {
            ReadOutcome::Read { snapshot, state } => {
                *reads = ItemReads {
                    latest: Some(Latest {
                        received_at: now,
                        read_at,
                        machine,
                        snapshot,
                        state,
                    }),
                    ..ItemReads::default()
                };
                note_newest(newest, &read.url, read_at);
                self.wanted.remove(&read.url);
            }
            ReadOutcome::Failed { errors } => {
                reads.failed.insert(machine);
                let later =
                    (reads.failure.as_ref()).is_none_or(|failure| read_at >= failure.read_at);
                if later {
                    reads.failure = Some(Failure { read_at, errors });
                }
            }
        }
    }
}

fn note_newest(newest: &mut HashMap<String, UnixTime>, url: &str, began: UnixTime) {
    let noted = newest.entry(url.to_owned()).or_insert(began);
    *noted = (*noted).max(began);
}

#[cfg(test)]
mod tests;
