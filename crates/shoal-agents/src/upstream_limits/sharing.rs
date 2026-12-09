//! What this machine shares of its upstream limits with a hub's other
//! machines, and what it heard of theirs.
//! [Upstream limits](../../../../docs/design/hub.md#upstream-limits) says
//! how they combine.
use std::collections::HashMap;

use shoal_daemon_base::shared_limits::Elsewhere;
use shoal_protocol::hub::upstream_limits::{
    KeyReport, LimitsReport, ReportedLift, ReportedLimit, SharedKey,
};

use super::standing::{Attempts, Key, Met, Route};
use crate::time::UnixTime;

pub mod merge;

use merge::{Heard, Merged};

/// This machine's side of the limits it shares.
#[derive(Debug, Default)]
pub struct Shared {
    /// When this machine heard of the limit of each key that its proxies
    /// met, while one stands.
    reported: HashMap<Key, UnixTime>,
    /// The lifts this machine found, while a limit another machine
    /// reported before them may stand.
    lifts: HashMap<Key, ReportedLift>,
    /// What the other machines' reports say together, by key.
    elsewhere: HashMap<Key, Merged>,
}

/// What news of the other machines' reports brings.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// The limits another machine met that stand now and stood not before.
    pub limits: Vec<(Key, Heard<ReportedLimit>)>,
    /// The lifts another machine found since, which lift this machine's
    /// limits of their keys.
    pub lifts: Vec<(Key, Heard<ReportedLift>)>,
}

impl Key {
    /// The key other machines know it by; none for one of an agent's own
    /// login, which stays on its machine.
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

/// What the reports of `machines` say together, by key.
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
    /// Note that this machine heard of a new limit of `key` at `now`.
    pub fn met(&mut self, key: &Key, now: UnixTime) {
        self.reported.insert(key.clone(), now);
    }

    /// When this machine heard of the limit of `key` it reports.
    pub fn reported(&self, key: &Key) -> Option<UnixTime> {
        self.reported.get(key).copied()
    }

    /// Keep `lift`, which this machine found of `key`, for the others.
    pub fn found(&mut self, key: &Key, lift: ReportedLift) {
        if key.shared().is_some() {
            self.lifts.insert(key.clone(), lift);
        }
    }

    /// Forget when this machine heard of the limit of `key`, which lifted.
    pub fn lifted(&mut self, key: &Key) {
        self.reported.remove(key);
    }

    /// The limits other machines met that stand at `now`, but those a
    /// lift this machine found came at or after.
    pub fn standing(&self, now: UnixTime) -> impl Iterator<Item = (&Key, &Heard<ReportedLimit>)> {
        (self.elsewhere.iter()).filter_map(move |(key, merged)| {
            let limit = merged.standing(now)?;
            let lifted = (self.lifts.get(key)).is_some_and(|lift| lift.at >= limit.value.reported);
            (!lifted).then_some((key, limit))
        })
    }

    /// When another machine last probed `key`.
    pub fn probed(&self, key: &Key) -> Option<UnixTime> {
        self.elsewhere.get(key)?.probed
    }

    /// Take `elsewhere`, what the other machines' reports say now, at
    /// `now`, returning what it brings: the limits that newly stand, and
    /// the new lifts that came at or after this machine's limit of their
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

    /// This machine's report: for each shared key, the limit of `local`,
    /// what stands of its own proxies' limits, the lift it found and its
    /// last probe in `attempts`.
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

    /// Forget what no longer matters at `now`, with `local` the limits of
    /// this machine's own proxies that stand: when it heard of a limit that
    /// no longer stands, and a lift once no other machine's limit of its
    /// key ends after `now`.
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
