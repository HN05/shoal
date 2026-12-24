//! This machine's side of the polls a hub's machines share, which
//! [shared polls](../../../docs/design/links.md#shared-polls) describes:
//! what it announces, the reads it shares, and what the hub told it of the
//! other machines' polls and reads. The links poll reads it, and the hub's
//! link carries it.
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

/// The release this machine runs, which a shared read must come from for
/// this machine to take it.
pub const RELEASE: &str = env!("CARGO_PKG_VERSION");

/// Reads waiting to go to the hub before the oldest is dropped; a dropped
/// read only makes the others wait for the next.
const QUEUED_READS: usize = 256;

pub struct SharedPolls {
    polls: Mutex<Polls>,
    /// What this machine announces now.
    announced: watch::Sender<PollsReport>,
    /// The reads this machine shares, for the hub's link to send.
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
    /// What the hub told this machine, while its news reaches it.
    joined: Option<Joined>,
    /// When the newest whole read of each item began that this machine
    /// made or took. It outlives the hub's link, so a read that began
    /// before it and arrives once the link opens again is ignored.
    newest: HashMap<String, UnixTime>,
    /// This machine and the roster the hub last told it, which outlive
    /// the link, so that a machine cut off knows how many others may wait
    /// to drive a queue.
    last_heard: Option<(MemberId, Vec<MachinePolls>)>,
}

/// A read this machine made, waiting for the hub's link to send it.
#[derive(Debug, Clone)]
pub struct Unsent {
    url: String,
    outcome: ReadOutcome,
    began: Instant,
}

impl Unsent {
    /// The read of the item at `url` that began at `began` and found
    /// `outcome`.
    pub fn new(url: String, outcome: ReadOutcome, began: Instant) -> Self {
        Self {
            url,
            outcome,
            began,
        }
    }

    /// The read as it is sent now, aged by the time since it began, so its
    /// wait to be sent counts.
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

/// What the hub told a machine of the shared polls.
struct Joined {
    own: MemberId,
    /// Every machine's polls, as the hub last told them.
    roster: Vec<MachinePolls>,
    /// Whether the hub has told the roster since the link opened.
    heard: bool,
    /// What this machine knows of each item's reads, by its URL.
    reads: HashMap<String, ItemReads>,
    /// When this machine first wanted each item read that it has no whole
    /// read of, which a takeover counts from.
    wanted: HashMap<String, UnixTime>,
}

/// What a machine knows of an item's reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemReads {
    /// The latest whole read.
    pub latest: Option<Latest>,
    /// The machines whose reads failed since the latest whole read.
    pub failed: BTreeSet<MemberId>,
    /// The latest of those failures, which a follower takes to report it.
    pub failure: Option<Failure>,
    /// Whether a read from another release came since the latest whole
    /// read, which this machine cannot take.
    pub refused: bool,
}

/// A failed read of an item.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    /// When the read began, by this machine's clock.
    pub read_at: UnixTime,
    /// Each source it could not read, with its error.
    pub errors: BTreeMap<String, String>,
}

/// A whole read of an item.
#[derive(Debug, Clone, PartialEq)]
pub struct Latest {
    /// When this machine received it, by its own clock.
    pub received_at: UnixTime,
    /// When the read began, by this machine's clock.
    pub read_at: UnixTime,
    pub machine: MemberId,
    /// The item's activity snapshot, as this release records it.
    pub snapshot: serde_json::Value,
    pub state: Option<SnapshotState>,
}

/// The machines that may drive one repository's merge queue.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueDrivers {
    pub own: MemberId,
    pub drivers: Vec<MemberId>,
}

/// What a machine knows of one item it may read, for its turn to read it.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemShare {
    pub own: MemberId,
    pub url: String,
    /// The shortest interval a follower wants the item read at.
    pub interval: Duration,
    /// The machines whose spaces follow the item.
    pub followers: Vec<MemberId>,
    /// The machines that poll the item's forge.
    pub pollers: Vec<MemberId>,
    pub reads: ItemReads,
    /// When this machine first wanted the item read without a whole read.
    pub wanted_since: UnixTime,
}

impl SharedPolls {
    /// Take the hub's news as the machine `own` from now on, forgetting
    /// what an earlier link told.
    pub fn join(&self, own: MemberId) {
        self.lock().joined = Some(Joined {
            own,
            roster: Vec::new(),
            heard: false,
            reads: HashMap::new(),
            wanted: HashMap::new(),
        });
    }

    /// Stop taking the hub's news, as once the link closes: each machine
    /// then polls its own items.
    pub fn leave(&self) {
        self.lock().joined = None;
    }

    /// Take `news` from the hub, received at `now`.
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

    /// What this machine announces, as it changes.
    pub fn announcements(&self) -> watch::Receiver<PollsReport> {
        self.announced.subscribe()
    }

    /// The reads this machine shares from now on.
    pub fn reads_to_share(&self) -> broadcast::Receiver<Unsent> {
        self.shared.subscribe()
    }

    /// Announce that this machine polls `hosts` for the others, keeping
    /// the items it follows.
    pub fn announce_hosts(&self, mut hosts: Vec<String>) {
        hosts.sort();
        hosts.dedup();
        self.announced.send_if_modified(|report| {
            let changed = report.hosts != hosts;
            report.hosts = hosts;
            changed
        });
    }

    /// Announce that this machine may drive the merge queues of `queues`,
    /// keeping the rest of what it announces.
    pub fn announce_queues(&self, mut queues: Vec<String>) {
        queues.sort();
        queues.dedup();
        self.announced.send_if_modified(|report| {
            let changed = report.queues != queues;
            report.queues = queues;
            changed
        });
    }

    /// Announce what this machine's reviews say of queued PRs, keeping the
    /// rest of what it announces.
    /// None says this machine has not worked them out.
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

    /// What this machine announces of its reviews' verdicts.
    pub fn own_gates(&self) -> Option<GateAnnouncement> {
        self.announced.borrow().gates.clone()
    }

    /// What each machine, this one included, announces of its reviews'
    /// verdicts; none until the hub's news reaches this machine.
    pub fn heard_gates(&self) -> Option<Vec<Option<GateAnnouncement>>> {
        let announced = self.announced.borrow().clone();
        let state = self.lock();
        let joined = state.joined.as_ref().filter(|joined| joined.heard)?;
        let machines = joined.machines(&announced).into_iter();
        Some(machines.map(|polls| polls.report.gates).collect())
    }

    /// The machines that may drive the merge queue of `repository`, as
    /// [`announce_queues`](Self::announce_queues) names it; none while no
    /// hub's news reaches this machine.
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

    /// How many other machines announced that they may drive the queue of
    /// `repository` in the last roster the hub told this machine, even
    /// after the link closed.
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

    /// Announce that this machine's spaces follow `follows`, keeping the
    /// hosts it polls, and forget the newest reads of the items they no
    /// longer follow.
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

    /// Share `unsent`, a read this machine made, at `now`, and keep it as
    /// the item's latest.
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

    /// What this machine knows of the item `follow` names at `now`, for
    /// its turn to read it; none while no hub's news reaches it. The first
    /// call without a whole read of the item notes `now` as when this
    /// machine first wanted it read.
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
        // The interval `polls`' machine wants the item read at, when it follows it.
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

    /// The items other machines follow on the forges among `hosts` that
    /// this machine's spaces do not follow, which it polls for them.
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
    /// Every machine's polls, this machine's as it announces them now,
    /// before the hub tells it back.
    fn machines(&self, announced: &PollsReport) -> Vec<MachinePolls> {
        let others = (self.roster.iter()).filter(|polls| polls.machine != self.own);
        let own = MachinePolls {
            machine: self.own.clone(),
            report: announced.clone(),
        };
        others.cloned().chain([own]).collect()
    }

    /// Take `roster`, forgetting the reads of items no machine follows.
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

    /// Take `read`, which `machine` made, received at `now`. A read that began before the item's `newest`
    /// whole read tells nothing newer, as when two machines' reads cross on
    /// their way here.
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

/// Note that a whole read of the item at `url` began at `began`.
fn note_newest(newest: &mut HashMap<String, UnixTime>, url: &str, began: UnixTime) {
    let noted = newest.entry(url.to_owned()).or_insert(began);
    *noted = (*noted).max(began);
}

#[cfg(test)]
mod tests;
