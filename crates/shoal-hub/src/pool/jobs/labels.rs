//! As the hub: the labels each machine's runner last polled its
//! repositories' forges for, which decide the CI jobs the pool offers it,
//! as `docs/design/runner.md#the-hub-pools-the-jobs` says. The hub keeps
//! them in memory: after a restart it offers a machine the jobs of a
//! repository once the machine reports that repository again.
use std::{collections::HashMap, sync::Mutex};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::model::RunnerLabels as Polled;

/// The labels each machine's runner last polled for, kept as the reports
/// come.
#[derive(Default)]
pub(crate) struct RunnerLabels(Mutex<Labels>);

/// The labels each machine's runner takes jobs on, by machine and by the
/// origin of the repository it polled, in the form the forge matches them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Labels(HashMap<(MemberId, String), Polled>);

impl Labels {
    /// Whether the runner of `machine` takes a job of the repository of
    /// `origin` that runs on `labels`, as [`Polled::take`] says. A machine
    /// that never reported the repository takes none.
    pub(crate) fn cover(&self, machine: &MemberId, origin: &str, labels: &[String]) -> bool {
        let polled = self.0.get(&(machine.clone(), origin.to_owned()));
        polled.is_some_and(|polled| polled.take(labels))
    }

    /// Keep `labels` as those the runner of `machine` takes the jobs of the
    /// repository of `origin` on.
    pub(crate) fn keep(&mut self, machine: &MemberId, origin: &str, labels: Polled) {
        self.0.insert((machine.clone(), origin.to_owned()), labels);
    }
}

impl RunnerLabels {
    /// Keep `labels`, which the latest report of `machine` for the
    /// repository of `origin` polled for.
    pub(crate) fn keep(&self, machine: &MemberId, origin: &str, labels: Polled) {
        self.lock().keep(machine, origin, labels);
    }

    /// The labels the hub knows now.
    pub(crate) fn current(&self) -> Labels {
        self.lock().clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Labels> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}

#[cfg(test)]
mod tests;
