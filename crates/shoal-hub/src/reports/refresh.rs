//! A pass of a machine's report: derive again what changed of its spaces,
//! its holds and its registrations, against what it last sent.
use std::collections::BTreeSet;

use anyhow::Result;
use shoal_protocol::{
    hub::directory::{RegisteredRepository, Report},
    placement::speeds::Medians,
};

use super::{
    inputs::Spaces,
    sent::{Applied, Sent},
    summaries::Origins,
};
use crate::{Hub, daemon::Daemon, directory::Held};

/// What a machine last sent the hub of its spaces.
#[derive(Default)]
pub(super) struct Reporting {
    pub sent: Sent,
    pub held: Held,
    pub registered: Vec<RegisteredRepository>,
    /// The origins the registrations read.
    pub origins: Origins,
    /// The origins the summaries read.
    pub summary_origins: Origins,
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
        reporting.registered = self.registrations(daemon, &mut reporting.origins).await?;
        let origins = &mut reporting.summary_origins;
        let derived = self.space_summaries(daemon, origins, None).await?;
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
        let registered = self.registrations(daemon, &mut reporting.origins).await?;
        if registered == reporting.registered {
            return Ok(None);
        }
        reporting.registered = registered.clone();
        Ok(Some(registered))
    }

    /// Derive again the summaries of `spaces`, of the spaces whose
    /// summaries read what changed of them and of the spaces of each
    /// repository whose origin a derivation found changed, and report what
    /// changed.
    pub(super) async fn refresh_summaries(
        &self,
        daemon: &dyn Daemon,
        reporting: &mut Reporting,
        spaces: Spaces,
    ) -> Result<Option<Report>> {
        let origins = &mut reporting.summary_origins;
        let mut among = match spaces {
            Spaces::Every => {
                let derived = self.space_summaries(daemon, origins, None).await?;
                origins.take_changed();
                return Ok(reporting.sent.replace(derived)?.report());
            }
            Spaces::Among(among) => among,
        };
        let mut applied = Applied::default();
        let mut derived = BTreeSet::new();
        while !among.is_empty() {
            let summaries = (self.space_summaries(daemon, origins, Some(&among))).await?;
            let mut next = reporting.sent.apply(&among, summaries)?;
            derived.extend(among);
            among = std::mem::take(&mut next.relatives);
            for repository in origins.take_changed() {
                among.extend(reporting.sent.of_repository(&repository).cloned());
            }
            among.retain(|id| !derived.contains(id));
            applied.extend(next);
        }
        Ok(applied.report())
    }
}
