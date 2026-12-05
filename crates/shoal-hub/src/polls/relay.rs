//! As the hub: what each connected machine announced of the shared polls,
//! and each followed item's latest whole read, kept in memory only. The hub
//! relays them and decides nothing.
use std::{
    collections::{BTreeMap, HashMap},
    sync::Mutex,
    time::Duration,
};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::polls::{MachinePolls, PollNews, PollsReport, ReadOutcome, SharedRead};
use tokio::{sync::broadcast, time::Instant};

/// The changes a follower may fall behind by before its stream ends.
const QUEUED_NEWS: usize = 1024;

pub(crate) struct Relay {
    state: Mutex<State>,
    news: broadcast::Sender<Relayed>,
}

/// News the relay passes on, to one machine or to each that takes it,
/// with when the relay sent it, which ages a read until it is written.
#[derive(Clone)]
pub(crate) struct Relayed {
    to: Option<MemberId>,
    news: PollNews,
    sent: Instant,
}

impl Default for Relay {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            news: broadcast::Sender::new(QUEUED_NEWS),
        }
    }
}

#[derive(Default)]
struct State {
    machines: BTreeMap<MemberId, PollsReport>,
    /// Each followed item's latest whole read, by the item's URL.
    latest: HashMap<String, Kept>,
}

/// A read the hub keeps, with the machine that made it and when the hub
/// received it, which ages it as it passes it on later.
struct Kept {
    machine: MemberId,
    read: SharedRead,
    received: Instant,
}

impl Kept {
    /// When the read began, by the hub's clock.
    fn began(&self) -> Instant {
        let age = Duration::from_millis(self.read.age_millis);
        self.received.checked_sub(age).unwrap_or(self.received)
    }
}

/// What a machine takes as it starts to follow the shared polls.
pub(crate) struct Following {
    /// The news to send at once: the roster, then the latest reads it takes.
    pub(crate) first: Vec<PollNews>,
    /// The news from then on, which the follower takes as
    /// [`Relay::takes`] says.
    pub(crate) news: broadcast::Receiver<Relayed>,
}

impl Relay {
    /// Take `report` as what `machine` announces now, and pass it the
    /// latest reads of the items it newly follows or polls.
    pub(crate) fn report(&self, machine: MemberId, report: PollsReport) {
        let mut state = self.lock();
        if state.machines.get(&machine) == Some(&report) {
            return;
        }
        let before: Vec<String> = (state.latest_taken(&machine).iter())
            .filter_map(read_url)
            .collect();
        state.machines.insert(machine.clone(), report);
        state.forget_unfollowed();
        self.send(None, PollNews::Roster(state.roster()));
        for news in state.latest_taken(&machine) {
            if read_url(&news).is_some_and(|url| !before.contains(&url)) {
                self.send(Some(machine.clone()), news);
            }
        }
    }

    /// Drop what `machine` announced, once its link ended: it leaves every
    /// item's ranking at once.
    pub(crate) fn leave(&self, machine: &MemberId) {
        let mut state = self.lock();
        if state.machines.remove(machine).is_none() {
            return;
        }
        state.forget_unfollowed();
        self.send(None, PollNews::Roster(state.roster()));
    }

    /// Pass on `read`, which `machine` made, keeping it as its item's
    /// latest when it is whole and some machine follows the item.
    pub(crate) fn share(&self, machine: MemberId, read: SharedRead) {
        let mut state = self.lock();
        if state.host(&read.url).is_none() {
            return;
        }
        if matches!(read.outcome, ReadOutcome::Read { .. }) {
            let kept = Kept {
                machine: machine.clone(),
                read: read.clone(),
                received: Instant::now(),
            };
            // Reads of two machines may cross on their way here.
            let newer =
                (state.latest.get(&read.url)).is_none_or(|latest| kept.began() >= latest.began());
            if newer {
                state.latest.insert(read.url.clone(), kept);
            }
        }
        self.send(None, PollNews::Read { machine, read });
    }

    /// Start following the shared polls as `machine`.
    pub(crate) fn follow(&self, machine: &MemberId) -> Following {
        let state = self.lock();
        // Subscribed under the lock, so no change falls between what it
        // reads now and what it follows.
        let news = self.news.subscribe();
        let mut first = vec![PollNews::Roster(state.roster())];
        first.extend(state.latest_taken(machine));
        Following { first, news }
    }

    /// The news in `relayed` that `machine` takes: every roster, and the
    /// reads others made of the items it follows or whose forges it polls.
    pub(crate) fn taken(&self, machine: &MemberId, relayed: Relayed) -> Option<PollNews> {
        let addressed = relayed.to.as_ref().is_none_or(|to| to == machine);
        let takes = addressed && self.lock().takes(machine, &relayed.news);
        takes.then(|| relayed.news.held(relayed.sent.elapsed()))
    }

    fn send(&self, to: Option<MemberId>, news: PollNews) {
        let sent = Instant::now();
        // Without a follower, nobody misses the news.
        let _ = self.news.send(Relayed { to, news, sent });
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl State {
    fn roster(&self) -> Vec<MachinePolls> {
        (self.machines.iter())
            .map(|(machine, report)| MachinePolls {
                machine: machine.clone(),
                report: report.clone(),
            })
            .collect()
    }

    /// The host of the item at `url`, as a machine that follows it names
    /// it; none when no machine follows it.
    fn host(&self, url: &str) -> Option<&str> {
        (self.machines.values())
            .flat_map(|report| report.follows.iter())
            .find(|follow| follow.url == url)
            .map(|follow| follow.host.as_str())
    }

    /// The latest reads `machine` takes.
    fn latest_taken(&self, machine: &MemberId) -> Vec<PollNews> {
        (self.latest.values())
            .map(|kept| PollNews::Read {
                machine: kept.machine.clone(),
                read: kept.read.clone().held(kept.received.elapsed()),
            })
            .filter(|news| self.takes(machine, news))
            .collect()
    }

    fn forget_unfollowed(&mut self) {
        let followed: Vec<String> = (self.latest.keys())
            .filter(|url| self.host(url).is_some())
            .cloned()
            .collect();
        self.latest.retain(|url, _| followed.contains(url));
    }

    fn takes(&self, machine: &MemberId, news: &PollNews) -> bool {
        let PollNews::Read { machine: by, read } = news else {
            return true;
        };
        let Some(report) = self.machines.get(machine).filter(|_| by != machine) else {
            return false;
        };
        let follows = report.follows.iter().any(|follow| follow.url == read.url);
        let polls = (self.host(&read.url))
            .is_some_and(|host| report.hosts.iter().any(|polled| polled == host));
        follows || polls
    }
}

/// The URL of the item a read in `news` read; none for a roster.
fn read_url(news: &PollNews) -> Option<String> {
    match news {
        PollNews::Read { read, .. } => Some(read.url.clone()),
        PollNews::Roster(_) => None,
    }
}

#[cfg(test)]
mod tests;
