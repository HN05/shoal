//! Continuing here a space another machine handed over as it shut down, or
//! that the hub took over from a machine that slept, from the package the
//! hub keeps of it. See `docs/design/hub.md`.

use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::packages::Departure,
    model::{ContinuedFrom, Space, TakenOver},
    state::WorkspaceState,
};

use super::receiving::Package;
use crate::restore::takeover_notes::Left;
use crate::{
    alerts::AlertKind,
    transfer::{Claim, ImportedMove},
};

impl Spaces {
    /// Continue here the space `id`, which left the machine named `from`
    /// for `departure`, from the package the hub keeps of it, and queue its
    /// agents' restores. Asked again for a space it `claimed` already, as
    /// once the hub lost its answer, it answers once the space is here and
    /// prepared, and at once while it is not here: its import recorded the
    /// space before it claimed it, so this machine removed it since, or the
    /// import did not open it, which `shoal restore` does. It never imports
    /// the package again, which would bring back a space removed here.
    pub async fn continue_handed_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        from: &str,
        (departure, claimed): (Departure, bool),
    ) -> Result<()> {
        if !claimed {
            return self.import_handed_over(daemon, id, (from, departure)).await;
        }
        match self.find_space(id).await? {
            Some(here) => self.wait_until_prepared(&here).await,
            None => Ok(()),
        }
    }

    /// Import the space `id`, which left the machine named `from` for
    /// `departure`, from the package the hub keeps of it. An import whose
    /// claim the hub took is this machine's space even when it then fails
    /// to open, which the user hears of here. Any other failure leaves the
    /// space on `from`.
    async fn import_handed_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, departure): (&str, Departure),
    ) -> Result<()> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("package.shoal");
        daemon.relay().fetch_package(id, &file).await?;
        let package = Package::File(std::fs::File::open(&file)?);
        match self.import_moved(package, &Claim::Takeover, true).await? {
            ImportedMove::Arrived { arrived, carried } => {
                let left = match departure {
                    Departure::HandedOver => Left::HandedOver(from),
                    Departure::WentDark => Left::Away(from),
                };
                let taken_over = (arrived.taken_over.as_ref()).map(|taken_over| (taken_over, left));
                (self.tell_moved_here(daemon, &arrived.space.id, from, taken_over)).await;
                let carried_over = (arrived.taken_over.as_ref()).map(from_the_package);
                for id in &carried {
                    let taken_over = carried_over.as_ref().map(|taken_over| (taken_over, left));
                    (self.tell_moved_here(daemon, id, from, taken_over)).await;
                }
                Ok(())
            }
            ImportedMove::Failed { error } => {
                let left = match departure {
                    Departure::HandedOver => format!("which machine {from} handed over"),
                    Departure::WentDark => {
                        format!("which the hub took over from machine {from} while it was away")
                    }
                };
                let message =
                    format!("Space {id}, {left}, is this machine's now but did not open: {error}");
                daemon
                    .coordination()
                    .notify(
                        daemon.coordination_daemon(),
                        None,
                        AlertKind::HandoverFailed,
                        message,
                    )
                    .await;
                Ok(())
            }
            ImportedMove::Refused { error } => bail!("{error}"),
            ImportedMove::Recorded { .. } => bail!("the import here recorded the space as removed"),
        }
    }

    /// Wait until `space`, which an import or a takeover brought here, is
    /// prepared: its worktree made and its setup run. A space without a
    /// worktree has nothing to wait for.
    async fn wait_until_prepared(&self, space: &Space) -> Result<()> {
        if space.worktree().is_none() {
            return Ok(());
        }
        let mut changed = shoal_store::lifecycle::watch(&self.store, &space.id);
        while self.workspace_by_id(&space.id).await?.state == WorkspaceState::Preparing {
            changed.changed().await;
        }
        Ok(())
    }
}

/// What a takeover continued a space its package carries from: the
/// package `own` continued from, which holds the carried space as it was.
fn from_the_package(own: &TakenOver) -> TakenOver {
    TakenOver {
        packaged_at: own.packaged_at,
        from: ContinuedFrom::Package,
    }
}

#[cfg(test)]
mod tests;
