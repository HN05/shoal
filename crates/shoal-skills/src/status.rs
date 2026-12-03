//! What the daemon last made of each source and of the clashes between
//! them, which `shoal skill ls` shows and which tells a new problem, to
//! alert about, from one the user already heard of.
use std::collections::{BTreeMap, BTreeSet};

use shoal_protocol::{skills::SkillOrigin, time::UnixTime};
use tokio::time::Instant;

#[derive(Debug, Default)]
pub(crate) struct Statuses {
    pub(crate) sources: BTreeMap<String, Status>,
    /// The clashes of the latest pass, which the user heard of.
    clashes: BTreeMap<String, SkillOrigin>,
}

#[derive(Debug, Default)]
pub(crate) struct Status {
    pub(crate) last_fetch: Option<UnixTime>,
    /// When a Git source is due to be fetched again.
    pub(crate) next_fetch: Option<Instant>,
    pub(crate) fetch: Problem,
    pub(crate) read: Problem,
}

/// The latest error of one step, such as a fetch.
#[derive(Debug, Default)]
pub(crate) struct Problem {
    pub(crate) error: Option<String>,
}

impl Problem {
    /// Record the step's latest outcome; whether it is an error other than
    /// the one before, which the user hears of. The same error again stays
    /// quiet until a success clears it.
    pub(crate) fn record(&mut self, error: Option<String>) -> bool {
        let new = error.is_some() && error != self.error;
        self.error = error;
        new
    }
}

impl Status {
    /// The error `shoal skill ls` shows: the fetch's, else the read's.
    pub(crate) fn error(&self) -> Option<&str> {
        (self.fetch.error.as_deref()).or(self.read.error.as_deref())
    }

    /// Forget what fetching recorded, for a source that is no Git source
    /// now, so no deadline of its earlier location wakes the daemon.
    pub(crate) fn forget_fetch(&mut self) {
        self.next_fetch = None;
        self.last_fetch = None;
        self.fetch = Problem::default();
    }

    pub(crate) fn due(&self, now: Instant) -> bool {
        self.next_fetch.is_none_or(|next| next <= now)
    }
}

impl Statuses {
    pub(crate) fn source(&mut self, name: &str) -> &mut Status {
        self.sources.entry(name.to_owned()).or_default()
    }

    /// Forget each source `enabled` does not name.
    pub(crate) fn retain(&mut self, enabled: &BTreeSet<String>) {
        self.sources.retain(|name, _| enabled.contains(name));
    }

    /// When the next Git source is due to be fetched.
    pub(crate) fn next_fetch(&self) -> Option<Instant> {
        self.sources
            .values()
            .filter_map(|status| status.next_fetch)
            .min()
    }

    /// Record a pass's `clashes`; those the user has not heard of in this
    /// shape, which the user hears of now.
    pub(crate) fn new_clashes(
        &mut self,
        clashes: &BTreeMap<String, SkillOrigin>,
    ) -> Vec<(String, SkillOrigin)> {
        let new = (clashes.iter())
            .filter(|(name, clash)| self.clashes.get(*name) != Some(*clash))
            .map(|(name, clash)| (name.clone(), clash.clone()))
            .collect();
        self.clashes = clashes.clone();
        new
    }
}

#[cfg(test)]
mod tests;
