//! As the hub: each machine's last report of its upstream limits, kept in
//! memory only. The hub passes them on and decides nothing.
use std::{collections::BTreeMap, sync::Mutex};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::upstream_limits::{LimitNews, LimitsReport, MachineLimits};
use tokio::sync::broadcast;

/// The changes a follower may fall behind by before its stream ends.
const QUEUED_NEWS: usize = 256;

pub(crate) struct Relay {
    machines: Mutex<BTreeMap<MemberId, MachineLimits>>,
    news: broadcast::Sender<LimitNews>,
}

impl Default for Relay {
    fn default() -> Self {
        Self {
            machines: Mutex::default(),
            news: broadcast::Sender::new(QUEUED_NEWS),
        }
    }
}

/// What a machine takes as it starts to follow the limits.
pub(crate) struct Following {
    /// Every other machine's report, to send at once.
    pub(crate) first: LimitNews,
    /// The news from then on, which the follower takes as
    /// [`Relay::taken`] says.
    pub(crate) news: broadcast::Receiver<LimitNews>,
}

impl Relay {
    /// Take `report` as what `machine`, named `name`, reports now, while
    /// `linked` says the link that sent it still serves the machine. It
    /// asks under the relay's lock, so a report that comes late from a
    /// link that closed cannot undo what a newer link reported.
    pub(crate) fn report_while(
        &self,
        machine: MemberId,
        name: String,
        report: LimitsReport,
        linked: impl FnOnce() -> bool,
    ) {
        let mut machines = self.lock();
        let reported = MachineLimits {
            machine: machine.clone(),
            name,
            report,
        };
        if machines.get(&machine) == Some(&reported) || !linked() {
            return;
        }
        machines.insert(machine, reported.clone());
        // Without a follower, nobody misses the news.
        let _ = self.news.send(LimitNews::Machine(reported));
    }

    /// Drop what `machine` reported, once the hub revoked it or it left.
    pub(crate) fn forget(&self, machine: &MemberId) {
        self.forget_while(machine, || true);
    }

    /// Drop what `machine` reported while `unlinked` says no link of it is
    /// open, as once its link ended: a machine that cannot answer for its
    /// limit would hold the others' agents with nobody to probe it. It asks
    /// under the relay's lock, where a new link's report asks
    /// [`Self::report_while`], so a teardown cannot drop what a link that
    /// opened meanwhile reported.
    pub(crate) fn forget_while(&self, machine: &MemberId, unlinked: impl FnOnce() -> bool) {
        let mut machines = self.lock();
        if !machines.contains_key(machine) || !unlinked() {
            return;
        }
        machines.remove(machine);
        let machine = machine.clone();
        // Without a follower, nobody misses the news.
        let _ = self.news.send(LimitNews::Dropped { machine });
    }

    /// Start following the limits as `machine`.
    pub(crate) fn follow(&self, machine: &MemberId) -> Following {
        let machines = self.lock();
        // Subscribed under the lock, so no change falls between what it
        // reads now and what it follows.
        let news = self.news.subscribe();
        let others = (machines.values())
            .filter(|reported| reported.machine != *machine)
            .cloned()
            .collect();
        Following {
            first: LimitNews::Whole(others),
            news,
        }
    }

    /// The news in `news` that `machine` takes: all but its own reports.
    pub(crate) fn taken(machine: &MemberId, news: LimitNews) -> Option<LimitNews> {
        match &news {
            LimitNews::Machine(reported) if reported.machine == *machine => None,
            _ => Some(news),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<MemberId, MachineLimits>> {
        self.machines
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests;
