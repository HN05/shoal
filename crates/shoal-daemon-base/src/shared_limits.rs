//! This machine's side of the upstream limits a hub's machines share, which
//! [upstream limits](../../../docs/design/hub.md#upstream-limits) describes:
//! what it reports, and what the hub told it of the other machines'
//! reports. The agents read and write it, and the hub's link carries it.
use std::collections::BTreeMap;

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::upstream_limits::{LimitNews, LimitsReport, MachineLimits};
use tokio::sync::watch;

/// The other machines' reports, by machine.
pub type Elsewhere = BTreeMap<MemberId, MachineLimits>;

pub struct SharedLimits {
    /// What this machine reports now.
    reported: watch::Sender<LimitsReport>,
    /// What the hub last told of the other machines. It outlives the link,
    /// so a machine whose link is down keeps what it last heard, until it
    /// leaves the hub.
    elsewhere: watch::Sender<Elsewhere>,
}

impl Default for SharedLimits {
    fn default() -> Self {
        Self {
            reported: watch::Sender::new(LimitsReport::default()),
            elsewhere: watch::Sender::new(Elsewhere::new()),
        }
    }
}

impl SharedLimits {
    /// Report `report` from now on, telling the hub's link when it changed.
    pub fn report(&self, report: LimitsReport) {
        self.reported.send_if_modified(|reported| {
            let changed = *reported != report;
            *reported = report;
            changed
        });
    }

    /// What this machine reports, as it changes.
    pub fn reports(&self) -> watch::Receiver<LimitsReport> {
        self.reported.subscribe()
    }

    /// Take `news` from the hub.
    pub fn take(&self, news: LimitNews) {
        self.elsewhere.send_modify(|elsewhere| match news {
            LimitNews::Whole(machines) => {
                *elsewhere = (machines.into_iter())
                    .map(|machine| (machine.machine.clone(), machine))
                    .collect();
            }
            LimitNews::Machine(machine) => {
                elsewhere.insert(machine.machine.clone(), machine);
            }
            LimitNews::Dropped { machine } => {
                elsewhere.remove(&machine);
            }
        });
    }

    /// Forget what the hub told of the other machines, once this machine
    /// is in no hub.
    pub fn forget_others(&self) {
        self.elsewhere.send_if_modified(|elsewhere| {
            let had = !elsewhere.is_empty();
            elsewhere.clear();
            had
        });
    }

    /// What the hub told of the other machines, as it changes.
    pub fn elsewhere(&self) -> watch::Receiver<Elsewhere> {
        self.elsewhere.subscribe()
    }
}

#[cfg(test)]
mod tests;
