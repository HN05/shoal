//! Continuing here a space another machine handed over as it shut down, or
//! that the hub took over from a machine that slept, from the package the
//! hub keeps of it. See `docs/design/hub.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::packages::Departure,
    model::{RemovedKind, Space},
    state::WorkspaceState,
};

use super::receiving::Package;
use crate::{
    alerts::AlertKind,
    transfer::{Claim, ImportedMove},
};

impl Spaces {
    /// Queues its agents' restores. An import whose claim the hub took is
    /// this machine's space even when it then fails to open, which the user
    /// hears of here. Any other failure leaves the space on `from`. Asked
    /// again for a space that arrived, as once the hub's call lost its
    /// answer, it answers once the space is prepared.
    pub async fn continue_handed_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        from: &str,
        departure: Departure,
    ) -> Result<()> {
        if let Some(arrived) = self.find_space(id).await? {
            return self.wait_until_prepared(&arrived).await;
        }
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("package.shoal");
        daemon.relay().fetch_package(id, &file).await?;
        self.wait_for_the_workspace_of(&file).await?;
        let package = Package::File(std::fs::File::open(&file)?);
        match self.import_moved(package, &Claim::Takeover, true).await? {
            ImportedMove::Arrived { arrived, carried } => {
                let arrived = std::iter::once(&arrived.space.id).chain(&carried);
                self.tell_arrived(daemon, arrived, from).await;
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

    /// Wait until the workspace in whose worktree the chat the package
    /// `file` holds ran is prepared here, when it is here: an import or a
    /// takeover that brought it may still run its setup, and a chat opens
    /// only in a ready workspace.
    async fn wait_for_the_workspace_of(&self, file: &std::path::Path) -> Result<()> {
        let mut input = std::io::BufReader::new(std::fs::File::open(file)?);
        let manifest = crate::transfer::read_manifest(&mut input)?;
        let RemovedKind::Chat { chat } = &manifest.space.record.kind else {
            return Ok(());
        };
        let Some(workspace) = &chat.workspace else {
            return Ok(());
        };
        match self.find_space(&workspace.id).await? {
            Some(here) => self.wait_until_prepared(&here).await,
            None => Ok(()),
        }
    }

    /// Wait until `space`, a workspace an import brings here, is prepared:
    /// its worktree made and its setup run, which a chat in its worktree
    /// needs. A chat has nothing to wait for.
    async fn wait_until_prepared(&self, space: &Space) -> Result<()> {
        if space.worktree().is_none() {
            return Ok(());
        }
        // Subscribe before reading, so a change in between still wakes.
        let mut changed = self.store.watch_changes();
        while self.workspace_by_id(&space.id).await?.state == WorkspaceState::Preparing {
            changed.changed().await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
