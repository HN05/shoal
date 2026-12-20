use std::collections::{BTreeMap, BTreeSet};

use shoal_store::State as RecordState;
use shoal_store::watches::Changes;

use crate::starts::records;
use crate::time::UnixTime;

/// The starts the driver's next pass checks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Work {
    every_start: bool,
    launches: BTreeSet<String>,
}

impl Work {
    pub(super) fn every_start() -> Self {
        Self {
            every_start: true,
            launches: BTreeSet::new(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        !self.every_start && self.launches.is_empty()
    }

    /// The driver's interests name each start by its launch, whichever
    /// record changed.
    pub(super) fn add_changes(&mut self, changes: Option<Changes>) {
        match changes {
            Some(Changes::Keys(keys)) => {
                let launches = keys.into_iter().map(|(_, key)| key.as_str().to_owned());
                self.launches.extend(launches);
            }
            Some(Changes::Rebuild) => self.every_start = true,
            None => {}
        }
    }

    pub(super) fn add_launches(&mut self, launches: impl IntoIterator<Item = String>) {
        self.launches.extend(launches);
    }

    pub(super) fn launches(&self, state: &RecordState) -> Vec<String> {
        if self.every_start {
            records::launches(state)
        } else {
            self.launches.iter().cloned().collect()
        }
    }
}

/// When the driver checks each waiting start again with no change to it.
#[derive(Debug, Default)]
pub(super) struct Deadlines(BTreeMap<String, UnixTime>);

impl Deadlines {
    /// A pass of every start answers for every start, so it replaces the
    /// deadlines of starts that went.
    pub(super) fn record(&mut self, work: &Work, checked: Vec<(String, Option<UnixTime>)>) {
        if work.every_start {
            self.0.clear();
        }
        for (launch, until) in checked {
            match until {
                Some(until) => self.0.insert(launch, until),
                None => self.0.remove(&launch),
            };
        }
    }

    pub(super) fn take_due(&mut self, now: UnixTime) -> Vec<String> {
        let due: Vec<String> = (self.0.iter())
            .filter(|(_, until)| **until <= now)
            .map(|(launch, _)| launch.clone())
            .collect();
        for launch in &due {
            self.0.remove(launch);
        }
        due
    }

    pub(super) fn next(&self) -> Option<UnixTime> {
        self.0.values().min().copied()
    }
}

#[cfg(test)]
mod tests;
