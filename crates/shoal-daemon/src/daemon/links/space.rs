use anyhow::Result;
use shoal_links::space::LinkSpace;

use crate::{config::Effective, daemon::Manager};

impl Manager {
    pub(crate) async fn acting_settings(&self, space: &LinkSpace) -> Result<Effective> {
        let config = self.config();
        (self
            .repositories
            .space_settings_from(self, &config, space, Some(space.repository_id())))
        .await
    }
}

pub(crate) use shoal_store::spaces::lacks_worktree;

#[cfg(test)]
mod tests;
