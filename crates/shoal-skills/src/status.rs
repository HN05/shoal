use std::collections::{BTreeMap, BTreeSet};

use shoal_protocol::{skills::SkillOrigin, time::UnixTime};
use tokio::time::Instant;

#[derive(Debug, Default)]
pub(crate) struct Statuses {
    pub(crate) sources: BTreeMap<String, Status>,
    clashes: BTreeMap<String, SkillOrigin>,
    instruction_problems: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Status {
    pub(crate) last_fetch: Option<UnixTime>,
    pub(crate) next_fetch: Option<Instant>,
    pub(crate) fetch: Problem,
    pub(crate) read: Problem,
    pub(crate) instructions: Problem,
}

#[derive(Debug, Default)]
pub(crate) struct Problem {
    pub(crate) error: Option<String>,
}

impl Problem {
    /// The same error again stays quiet until a success clears it.
    pub(crate) fn record(&mut self, error: Option<String>) -> bool {
        let new = error.is_some() && error != self.error;
        self.error = error;
        new
    }
}

impl Status {
    pub(crate) fn error(&self) -> Option<&str> {
        (self.fetch.error.as_deref())
            .or(self.read.error.as_deref())
            .or(self.instructions.error.as_deref())
    }

    /// For a source that is no Git source now, so no deadline of its
    /// earlier location wakes the daemon.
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

    pub(crate) fn retain(&mut self, enabled: &BTreeSet<String>) {
        self.sources.retain(|name, _| enabled.contains(name));
    }

    pub(crate) fn next_fetch(&self) -> Option<Instant> {
        self.sources
            .values()
            .filter_map(|status| status.next_fetch)
            .min()
    }

    /// The problems not reported yet. A pass over every file also forgets
    /// those it no longer finds, so they report again should they return.
    pub(crate) fn new_instruction_problems(
        &mut self,
        problems: BTreeSet<String>,
        every_file: bool,
    ) -> Vec<String> {
        let new = problems
            .difference(&self.instruction_problems)
            .cloned()
            .collect();
        if every_file {
            self.instruction_problems = problems;
        } else {
            self.instruction_problems.extend(problems);
        }
        new
    }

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
