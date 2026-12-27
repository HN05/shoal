//! Absorbing a space: another takes its worktree accesses, its records and
//! the spaces below it, and then it goes. No branch or file changes.
mod parties;
mod records;
mod report;
mod transfer;

use crate::Spaces;
use crate::daemon::Daemon;
use std::sync::Arc;

use anyhow::Result;

use super::{removal::UnsavedWork, scope::Caller};
use shoal_protocol::{
    absorb::{Absorb, Absorbed},
    space_names::SpaceSelector,
};

impl Spaces {
    /// Returns once the accesses and records moved and the removal passed its
    /// first checks; the removal goes on in the background.
    pub async fn absorb_space(
        &self,
        daemon: &Arc<dyn Daemon>,
        request: &Absorb,
        caller: &Caller,
    ) -> Result<Absorbed> {
        let parties = self.absorb_parties(&**daemon, request, caller).await?;
        if parties.forced {
            self.stop_absorbed(&**daemon, &parties).await?;
        }
        let transferred = self.transfer(&parties).await?;
        let taken = self.take_over(&**daemon, &parties, caller).await?;
        let absorbed = parties.absorbed(transferred, taken);
        self.report_absorb(&**daemon, &absorbed, caller).await;
        let target = SpaceSelector::id(&parties.target.id);
        // Every worktree and child moved, so the removal may take none.
        let nothing = UnsavedWork::taking(Vec::new());
        (self.start_removal(daemon, &target, nothing, caller, parties.release_holds)).await?;
        Ok(absorbed)
    }
}
