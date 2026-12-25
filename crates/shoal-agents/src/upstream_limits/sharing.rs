use std::collections::HashMap;

use shoal_daemon_base::shared_limits::Elsewhere;
use shoal_protocol::hub::upstream_limits::{
    KeyReport, LimitsReport, ReportedLift, ReportedLimit, SharedKey,
};

use super::standing::{Attempts, Key, Met, Route};
use crate::time::UnixTime;

pub mod merge;

use merge::{Heard, Merged};

#[derive(Debug, Default)]
pub struct Shared {
    reported: HashMap<Key, UnixTime>,
    lifts: HashMap<Key, ReportedLift>,
    elsewhere: HashMap<Key, Merged>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    pub limits: Vec<(Key, Heard<ReportedLimit>)>,
    pub lifts: Vec<(Key, Heard<ReportedLift>)>,
}

impl Key {
    pub fn shared(&self) -> Option<SharedKey> {
        match &self.route {
            Route::Account(account) => Some(SharedKey {
                account: account.clone(),
                model: self.model.clone(),
            }),
            Route::Tool(_) => None,
        }
    }

    fn of_shared(key: SharedKey) -> Self {
        Self {
            route: Route::Account(key.account),
            model: key.model,
        }
    }
}

pub fn elsewhere(machines: &Elsewhere) -> HashMap<Key, Merged> {
    let reports = (machines.values()).flat_map(|machine| {
        (machine.report.keys.iter()).map(|report| {
            let KeyReport {
                key,
                limit,
                lift,
                probed,
            } = report.clone();
            (key, Merged::of(&machine.name, limit, lift, probed))
        })
    });
    (merge::merge(reports).into_iter())
        .map(|(key, merged)| (Key::of_shared(key), merged))
        .collect()
}

impl Shared {
    pub fn met(&mut self, key: &Key, now: UnixTime) {
        self.reported.insert(key.clone(), now);
    }

    pub fn reported(&self, key: &Key) -> Option<UnixTime> {
        self.reported.get(key).copied()
    }

    pub fn found(&mut self, key: &Key, lift: ReportedLift) {
        if key.shared().is_some() {
            self.lifts.insert(key.clone(), lift);
        }
    }

    pub fn lifted(&mut self, key: &Key) {
        self.reported.remove(key);
    }

    pub fn standing(&self, now: UnixTime) -> impl Iterator<Item = (&Key, &Heard<ReportedLimit>)> {
        (self.elsewhere.iter()).filter_map(move |(key, merged)| {
            let limit = merged.standing(now)?;
            let lifted = (self.lifts.get(key)).is_some_and(|lift| lift.at >= limit.value.reported);
            (!lifted).then_some((key, limit))
        })
    }

    pub fn probed(&self, key: &Key) -> Option<UnixTime> {
        self.elsewhere.get(key)?.probed
    }

    /// A new lift counts when it came at or after this machine's limit of its
    /// key.
    pub fn take(&mut self, elsewhere: HashMap<Key, Merged>, now: UnixTime) -> Taken {
        let mut taken = Taken::default();
        for (key, merged) in &elsewhere {
            let before = self.elsewhere.get(key);
            if let Some(lift) = &merged.lift {
                let new = before.and_then(|before| before.lift.as_ref()) != Some(lift);
                let after = (self.reported(key)).is_none_or(|reported| lift.value.at >= reported);
                if new && after {
                    taken.lifts.push((key.clone(), lift.clone()));
                }
            }
            if let Some(limit) = merged.standing(now) {
                let new = before.and_then(|before| before.limit.as_ref()) != Some(limit);
                if new {
                    taken.limits.push((key.clone(), limit.clone()));
                }
            }
        }
        self.elsewhere = elsewhere;
        taken
    }

    pub fn report(
        &self,
        local: &HashMap<Key, Met>,
        attempts: &HashMap<Key, Attempts>,
    ) -> LimitsReport {
        let probed = (attempts.iter()).filter(|(_, attempts)| attempts.probed.is_some());
        let keys = (local.keys())
            .chain(self.lifts.keys())
            .chain(probed.map(|(key, _)| key));
        let mut shared: Vec<(SharedKey, &Key)> =
            keys.filter_map(|key| Some((key.shared()?, key))).collect();
        shared.sort_by(|a, b| a.0.cmp(&b.0));
        shared.dedup_by(|a, b| a.0 == b.0);
        let keys = (shared.into_iter())
            .map(|(shared, key)| KeyReport {
                key: shared,
                limit: local.get(key).map(|met| ReportedLimit {
                    limit: met.limit,
                    until: met.until,
                    reported: self.reported(key).unwrap_or(UnixTime::EPOCH),
                    api: met.api,
                }),
                lift: self.lifts.get(key).copied(),
                probed: attempts.get(key).and_then(|attempts| attempts.probed),
            })
            .collect();
        LimitsReport { keys }
    }

    pub fn forget_lapsed(&mut self, local: &HashMap<Key, Met>, now: UnixTime) {
        self.reported.retain(|key, _| local.contains_key(key));
        let elsewhere = &self.elsewhere;
        self.lifts.retain(|key, _| {
            (elsewhere.get(key))
                .and_then(|merged| merged.limit.as_ref())
                .is_some_and(|limit| limit.value.until > now)
        });
    }
}

#[cfg(test)]
mod tests;
