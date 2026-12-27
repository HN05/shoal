//! A pass of a machine's report: derive again what changed of its spaces,
//! its holds and its registrations, against what it last sent.
use std::collections::BTreeSet;

use anyhow::Result;
use shoal_protocol::{
    hub::directory::{RegisteredRepository, Report},
    hub::worktrees::WorktreesReport,
    placement::speeds::Medians,
};

use super::{
    inputs::Spaces,
    sent::{Applied, Sent},
};
use crate::{Hub, daemon::Daemon, directory::Held};

/// What a machine last sent the hub of its spaces.
#[derive(Default)]
pub(super) struct Reporting {
    pub sent: Sent,
    pub held: Held,
    pub registered: Vec<RegisteredRepository>,
    pub worktrees: WorktreesReport,
    pub medians: Option<Medians>,
}

impl Hub {
    /// Read every input of the report.
    pub(super) async fn read_reporting(
        &self,
        daemon: &dyn Daemon,
        reporting: &mut Reporting,
    ) -> Result<()> {
        reporting.held = self.held().await?;
        daemon.registrations().read_origins().await;
        // A measurement that ran beside the read may have missed the origins.
        self.capacity_changed();
        reporting.registered = self.registrations(daemon).await?;
        reporting.worktrees = self.worktrees();
        let derived = self.space_summaries(daemon, None).await?;
        reporting.sent.replace(derived)?;
        Ok(())
    }

    /// The holds, when they differ from those last sent.
    pub(super) async fn refresh_holds(&self, reporting: &mut Reporting) -> Result<Option<Held>> {
        let held = self.held().await?;
        if held == reporting.held {
            return Ok(None);
        }
        reporting.held = held.clone();
        Ok(Some(held))
    }

    /// The registrations, when they differ from those last sent.
    pub(super) async fn refresh_registrations(
        &self,
        daemon: &dyn Daemon,
        reporting: &mut Reporting,
    ) -> Result<Option<Vec<RegisteredRepository>>> {
        let registered = self.registrations(daemon).await?;
        if registered == reporting.registered {
            return Ok(None);
        }
        reporting.registered = registered.clone();
        Ok(Some(registered))
    }

    /// The worktrees, when they differ from those last sent.
    pub(super) fn refresh_worktrees(&self, reporting: &mut Reporting) -> Option<WorktreesReport> {
        let worktrees = self.worktrees();
        if worktrees == reporting.worktrees {
            return None;
        }
        reporting.worktrees = worktrees.clone();
        Some(worktrees)
    }

    fn worktrees(&self) -> WorktreesReport {
        self.records.worktrees().report(&self.store.state())
    }

    /// Derive again the summaries of `spaces` and of the spaces whose
    /// summaries read what changed of them, and report what changed.
    pub(super) async fn refresh_summaries(
        &self,
        daemon: &dyn Daemon,
        reporting: &mut Reporting,
        spaces: Spaces,
    ) -> Result<Option<Report>> {
        let mut among = match spaces {
            Spaces::Every => {
                let derived = self.space_summaries(daemon, None).await?;
                return Ok(reporting.sent.replace(derived)?.report());
            }
            Spaces::Among(among) => among,
        };
        let mut applied = Applied::default();
        let mut derived = BTreeSet::new();
        while !among.is_empty() {
            let summaries = (self.space_summaries(daemon, Some(&among))).await?;
            let mut next = reporting.sent.apply(&among, summaries)?;
            derived.extend(among);
            among = std::mem::take(&mut next.relatives);
            among.retain(|id| !derived.contains(id));
            applied.extend(next);
        }
        Ok(applied.report())
    }
}
