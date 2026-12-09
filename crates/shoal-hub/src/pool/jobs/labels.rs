//! As the hub: the labels each machine's runner last polled its
//! repositories' forges for, which decide the CI jobs the pool offers it,
//! as `docs/design/runner.md#the-hub-pools-the-jobs` says. The hub keeps
//! them in memory: after a restart it offers a machine the jobs of a
//! repository once the machine reports that repository again.
use std::{collections::HashMap, sync::Mutex};

use shoal_ids::member_ids::MemberId;

/// The labels each machine's runner last polled for, kept as the reports
/// come.
#[derive(Default)]
pub(crate) struct RunnerLabels(Mutex<Labels>);

/// The labels each machine's runner polls for, by machine and by the
/// origin of the repository it polled, in the form the forge matches them.
#[derive(Debug, Clone, Default)]
pub(crate) struct Labels(HashMap<(MemberId, String), Vec<String>>);

impl Labels {
    /// Whether the runner of `machine` takes a job of the repository of
    /// `origin` that runs on `labels`: the forge gives a runner the jobs
    /// whose labels it has, all of them. A machine that never reported the
    /// repository takes none.
    pub(crate) fn cover(&self, machine: &MemberId, origin: &str, labels: &[String]) -> bool {
        let polled = self.0.get(&(machine.clone(), origin.to_owned()));
        polled.is_some_and(|polled| super::decide::lists(polled, labels))
    }

    /// Keep `labels` as those the runner of `machine` polls the repository
    /// of `origin` for.
    pub(crate) fn keep(&mut self, machine: &MemberId, origin: &str, labels: Vec<String>) {
        self.0.insert((machine.clone(), origin.to_owned()), labels);
    }
}

impl RunnerLabels {
    /// Keep `labels`, which the latest report of `machine` for the
    /// repository of `origin` polled for.
    pub(crate) fn keep(&self, machine: &MemberId, origin: &str, labels: Vec<String>) {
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
