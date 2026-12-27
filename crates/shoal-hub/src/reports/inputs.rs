//! What a machine's report of its spaces reads, and how a pass learns which
//! of it changed: store watches that name the affected spaces, holds and
//! registrations, and the signals of what changes without a commit.
use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::Result;
use shoal_core::config::Config;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    repositories::RepositoryKind,
    watches::{Changes, Interest, Watch},
};
use tokio::{sync::watch, time::Instant};

use super::{Sink, capacity::Measured, settling};
use crate::{Hub, daemon::Daemon, pending_restores::PendingRestoreKind};

pub(super) struct Inputs {
    summaries: Watch,
    holds: Watch,
    registrations: Watch,
    worktrees: Watch,
    /// Threads show where another machine fetches their files.
    machine_name: Watch,
    agents: watch::Receiver<u64>,
    commands: watch::Receiver<u64>,
    config: watch::Receiver<Arc<Config>>,
    /// The spaces whose agents or commands the daemon tracked in memory at
    /// the last pass.
    tracked: BTreeSet<SpaceId>,
    availability: u64,
}

/// What changed since the last pass.
#[derive(Debug, Default)]
pub(super) struct Pending {
    pub spaces: Spaces,
    pub holds: bool,
    pub registrations: bool,
    pub worktrees: bool,
    pub measured: bool,
    pub asked: bool,
    /// The periodic pass, which reads every input again and reports.
    pub quiet: bool,
}

impl Pending {
    pub fn every(&mut self) {
        self.spaces = Spaces::Every;
        (self.holds, self.registrations, self.worktrees) = (true, true, true);
    }
}

/// The spaces whose summaries a pass derives again.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Spaces {
    Among(BTreeSet<SpaceId>),
    Every,
}

impl Default for Spaces {
    fn default() -> Self {
        Self::Among(BTreeSet::new())
    }
}

impl Spaces {
    pub fn extend(&mut self, ids: impl IntoIterator<Item = SpaceId>) {
        if let Self::Among(among) = self {
            among.extend(ids);
        }
    }

    fn take(&mut self, changes: Option<Changes>) {
        match changes {
            None => {}
            Some(Changes::Rebuild) => *self = Self::Every,
            Some(Changes::Keys(keys)) => {
                self.extend(
                    keys.into_iter()
                        .map(|(_, key)| SpaceId::from(key.as_str().to_owned())),
                );
            }
        }
    }
}

/// Which input woke the loop.
enum Woken {
    Store,
    /// The agents or waiting commands the daemon tracks in memory.
    Tracked,
    Config,
    Measured,
    Asked,
    Quiet,
}

impl Inputs {
    /// Watches the inputs, which the caller does before it first reads them,
    /// so a change in between still reaches the next pass.
    pub fn watch(hub: &Hub, daemon: &dyn Daemon, sink: &Sink<'_>) -> Self {
        let summaries = hub
            .store
            .watch_records(daemon.summaries().summary_interests());
        let holds = hub.records.spaces().hold_interests().into_iter();
        let holds = holds.chain([Interest::all::<PendingRestoreKind>()]);
        Self {
            summaries,
            holds: hub.store.watch_records(holds),
            registrations: hub.store.watch_records([Interest::all::<RepositoryKind>()]),
            worktrees: (hub.store).watch_records(hub.records.worktrees().interests()),
            machine_name: hub.store.watch_records([sink.machine_name_interest()]),
            agents: daemon.signals().watch_agents(),
            commands: daemon.signals().watch_waiting_commands(),
            config: hub.config.watch(),
            tracked: BTreeSet::new(),
            availability: hub.member.availability_changes(),
        }
    }

    /// The spaces the daemon tracks in memory now, which the caller reads
    /// with the first summaries.
    pub async fn track(&mut self, daemon: &dyn Daemon) {
        self.agents.borrow_and_update();
        self.commands.borrow_and_update();
        self.tracked = daemon.summaries().tracked_spaces().await;
    }

    /// Wait for a change, or for `quiet`, then settle and take every change
    /// since the last pass. A change during the pass that follows stays for
    /// the next.
    pub async fn next(
        &mut self,
        hub: &Hub,
        daemon: &dyn Daemon,
        measured: &mut watch::Receiver<Measured>,
        quiet: Instant,
    ) -> Result<Pending> {
        let woken = tokio::select! {
            () = self.summaries.ready() => Woken::Store,
            () = self.holds.ready() => Woken::Store,
            () = self.registrations.ready() => Woken::Store,
            () = self.worktrees.ready() => Woken::Store,
            () = self.machine_name.ready() => Woken::Store,
            changed = self.agents.changed() => changed.map(|()| Woken::Tracked)?,
            changed = self.commands.changed() => changed.map(|()| Woken::Tracked)?,
            changed = self.config.changed() => changed.map(|()| Woken::Config)?,
            changed = measured.changed() => changed.map(|()| Woken::Measured)?,
            () = hub.reported.asked.notified() => Woken::Asked,
            () = tokio::time::sleep_until(quiet) => Woken::Quiet,
        };
        let mut pending = Pending::default();
        let tracked = matches!(woken, Woken::Tracked);
        match woken {
            Woken::Store | Woken::Tracked => {}
            Woken::Config => pending.spaces = Spaces::Every,
            Woken::Measured => pending.measured = true,
            Woken::Asked => pending.asked = true,
            Woken::Quiet => pending.quiet = true,
        }
        tokio::time::sleep(settling(pending.asked)).await;
        self.take(hub, daemon, &mut pending, tracked).await;
        pending.measured |= measured.has_changed()?;
        Ok(pending)
    }

    async fn take(&mut self, hub: &Hub, daemon: &dyn Daemon, pending: &mut Pending, woken: bool) {
        pending.spaces.take(self.summaries.drain());
        pending.holds |= self.holds.drain().is_some();
        pending.registrations |= self.registrations.drain().is_some();
        pending.worktrees |= self.worktrees.drain().is_some();
        if self.machine_name.drain().is_some() {
            pending.spaces = Spaces::Every;
        }
        if self.config.has_changed().unwrap_or(false) {
            self.config.borrow_and_update();
            pending.spaces = Spaces::Every;
        }
        let availability = hub.member.availability_changes();
        if availability != self.availability {
            self.availability = availability;
            pending.spaces = Spaces::Every;
        }
        let signalled = |signal: &watch::Receiver<u64>| signal.has_changed().unwrap_or(false);
        if woken || signalled(&self.agents) || signalled(&self.commands) {
            self.agents.borrow_and_update();
            self.commands.borrow_and_update();
            let tracked = daemon.summaries().tracked_spaces().await;
            let moved = self.tracked.symmetric_difference(&tracked).cloned();
            pending.spaces.extend(moved.collect::<Vec<_>>());
            self.tracked = tracked;
        }
    }
}

#[cfg(test)]
mod tests;
