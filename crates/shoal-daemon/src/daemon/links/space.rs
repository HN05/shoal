//! What the daemon reads for the space a request about items comes from:
//! the settings it acts with, and whether it takes changes.

use anyhow::Result;
use shoal_links::space::LinkSpace;

use crate::{config::Effective, daemon::Manager};

impl Manager {
    /// The settings of the space in the repository it acts in.
    pub(crate) async fn acting_settings(&self, space: &LinkSpace) -> Result<Effective> {
        let config = self.config();
        (self
            .repositories
            .space_settings_from(self, &config, space, Some(space.repository_id())))
        .await
    }
}

/// Whether `id` names a space without a worktree, whose links change whenever
/// it runs.
pub(crate) use shoal_store::spaces::lacks_worktree;

#[cfg(test)]
mod tests;
