//! Continuing here a space another machine handed over as it shut down, or
//! that the hub took over from a machine that slept, from the package the
//! hub keeps of it. See `docs/design/hub.md`.
use std::{path::Path, time::Duration};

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

/// How long a chat waits for the workspace whose worktree it runs in to
/// arrive here, about as long as the hub waits for the chat to continue.
const ARRIVAL_WITHIN: Duration = Duration::from_secs(30 * 60);

impl Spaces {
    /// Continue here the space `id`, which left the machine named `from`
    /// for `departure`, from the package the hub keeps of it, and queue its
    /// agents' restores. Asked again for a space it `claimed` already, as
    /// once the hub lost its answer, it answers once the space is here and
    /// prepared; it imports the space again only while it is not here.
    pub async fn continue_handed_over(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        from: &str,
        (departure, claimed): (Departure, bool),
    ) -> Result<()> {
        if claimed && let Some(here) = self.find_space(id).await? {
            return self.wait_until_prepared(&here).await;
        }
        let imported = self.import_handed_over(daemon, id, (from, departure)).await;
        // An import an earlier ask began may have brought it meanwhile.
        match (imported, claimed) {
            (Err(error), true) => match self.find_space(id).await? {
                Some(here) => self.wait_until_prepared(&here).await,
                None => Err(error),
            },
            (imported, _) => imported,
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
    /// `file` holds ran is here and prepared, which the hub sends before the
    /// chat, since a chat opens only in a ready workspace. Its import or a
    /// takeover may still be under way.
    async fn wait_for_the_workspace_of(&self, file: &Path) -> Result<()> {
        let Some(workspace) = chat_workspace(file)? else {
            return Ok(());
        };
        let here = self.wait_until_here(&workspace).await?;
        self.wait_until_prepared(&here).await
    }

    /// The space `id` once it is here, which an import brings, for at most
    /// [`ARRIVAL_WITHIN`].
    async fn wait_until_here(&self, id: &SpaceId) -> Result<Space> {
        let arrived = async {
            // Subscribe before reading, so a change in between still wakes.
            let mut changed = self.store.watch_changes();
            loop {
                if let Some(here) = self.find_space(id).await? {
                    return Ok(here);
                }
                changed.changed().await?;
            }
        };
        match tokio::time::timeout(ARRIVAL_WITHIN, arrived).await {
            Ok(arrived) => arrived,
            Err(_) => bail!("workspace {id}, whose worktree the chat runs in, did not arrive here"),
        }
    }

    /// Wait until `space`, a workspace an import or a takeover brought here,
    /// is prepared: its worktree made and its setup run, which a chat in its
    /// worktree needs. A chat has nothing to wait for.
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

/// The workspace whose worktree the chat the package `file` holds ran in,
/// none for any other space.
fn chat_workspace(file: &Path) -> Result<Option<SpaceId>> {
    let mut input = std::io::BufReader::new(std::fs::File::open(file)?);
    let manifest = crate::transfer::read_manifest(&mut input)?;
    Ok(match manifest.space.record.kind {
        RemovedKind::Chat { chat } => chat.workspace.map(|workspace| workspace.id),
        _ => None,
    })
}

#[cfg(test)]
mod tests;
