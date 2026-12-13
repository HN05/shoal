//! The hub keeps the labels in memory: after a restart it offers a machine the jobs of a
//! repository once the machine reports that repository again.
use std::{collections::HashMap, sync::Mutex};

use shoal_ids::member_ids::MemberId;
use shoal_protocol::model::RunnerLabels as Polled;

#[derive(Default)]
pub(crate) struct RunnerLabels(Mutex<Labels>);

#[derive(Debug, Clone, Default)]
pub(crate) struct Labels(HashMap<(MemberId, String), Polled>);

impl Labels {
    pub(crate) fn cover(&self, machine: &MemberId, origin: &str, labels: &[String]) -> bool {
        let polled = self.0.get(&(machine.clone(), origin.to_owned()));
        polled.is_some_and(|polled| polled.take(labels))
    }

    pub(crate) fn keep(&mut self, machine: &MemberId, origin: &str, labels: Polled) {
        self.0.insert((machine.clone(), origin.to_owned()), labels);
    }
}

impl RunnerLabels {
    pub(crate) fn keep(&self, machine: &MemberId, origin: &str, labels: Polled) {
        self.lock().keep(machine, origin, labels);
    }

    pub(crate) fn current(&self) -> Labels {
        self.lock().clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Labels> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}

#[cfg(test)]
mod tests;
