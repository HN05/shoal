use std::collections::BTreeMap;

use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::upstream_limits::{LimitNews, LimitsReport, MachineLimits};
use tokio::sync::watch;

pub type Elsewhere = BTreeMap<MemberId, MachineLimits>;

pub struct SharedLimits {
    reported: watch::Sender<LimitsReport>,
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
    pub fn report(&self, report: LimitsReport) {
        self.reported.send_if_modified(|reported| {
            let changed = *reported != report;
            *reported = report;
            changed
        });
    }

    pub fn reports(&self) -> watch::Receiver<LimitsReport> {
        self.reported.subscribe()
    }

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

    pub fn forget_others(&self) {
        self.elsewhere.send_if_modified(|elsewhere| {
            let had = !elsewhere.is_empty();
            elsewhere.clear();
            had
        });
    }

    pub fn elsewhere(&self) -> watch::Receiver<Elsewhere> {
        self.elsewhere.subscribe()
    }
}

#[cfg(test)]
mod tests;
