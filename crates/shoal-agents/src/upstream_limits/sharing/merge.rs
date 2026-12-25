//! A machine's report joins the others' in any order, any number of times, to
//! the same result, so each machine finds the same limit standing however the
//! news reached it.
use std::collections::HashMap;

use shoal_protocol::hub::upstream_limits::{ReportedLift, ReportedLimit, SharedKey};
use shoal_protocol::time::UnixTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard<T> {
    pub machine: String,
    pub value: T,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Merged {
    pub limit: Option<Heard<ReportedLimit>>,
    pub lift: Option<Heard<ReportedLift>>,
    pub probed: Option<UnixTime>,
}

impl Merged {
    pub fn of(
        machine: &str,
        limit: Option<ReportedLimit>,
        lift: Option<ReportedLift>,
        probed: Option<UnixTime>,
    ) -> Self {
        Self {
            limit: limit.map(|limit| heard(machine, limit)),
            lift: lift.map(|lift| heard(machine, lift)),
            probed,
        }
    }

    /// Ties go by the rest of each value, so the order of the reports never
    /// matters.
    pub fn join(self, other: Self) -> Self {
        Self {
            limit: newest(self.limit, other.limit, |heard| {
                let limit = &heard.value;
                let api = limit.api.map(|api| api.as_str());
                (limit.reported, limit.until, limit.limit.as_str(), api)
            }),
            lift: newest(self.lift, other.lift, |heard| {
                (heard.value.at, heard.value.by.as_str())
            }),
            probed: self.probed.max(other.probed),
        }
    }

    /// A lift at or after the limit's report ends it.
    pub fn standing(&self, now: UnixTime) -> Option<&Heard<ReportedLimit>> {
        let limit = self.limit.as_ref()?;
        let lifted = (self.lift.as_ref()).is_some_and(|lift| lift.value.at >= limit.value.reported);
        (limit.value.until > now && !lifted).then_some(limit)
    }
}

fn heard<T>(machine: &str, value: T) -> Heard<T> {
    Heard {
        machine: machine.to_owned(),
        value,
    }
}

fn newest<T, O: Ord>(
    a: Option<Heard<T>>,
    b: Option<Heard<T>>,
    order: impl Fn(&Heard<T>) -> O,
) -> Option<Heard<T>> {
    match (a, b) {
        (Some(a), Some(b)) => {
            let a_first = (order(&a), &a.machine) >= (order(&b), &b.machine);
            Some(if a_first { a } else { b })
        }
        (a, b) => a.or(b),
    }
}

pub fn merge(reports: impl IntoIterator<Item = (SharedKey, Merged)>) -> HashMap<SharedKey, Merged> {
    let mut merged: HashMap<SharedKey, Merged> = HashMap::new();
    for (key, report) in reports {
        let joined = merged.remove(&key).unwrap_or_default().join(report);
        merged.insert(key, joined);
    }
    merged
}

#[cfg(test)]
mod tests;
