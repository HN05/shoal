//! A repository no other subsystem records a use of.
use std::path::Path;

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::repository_ids::RepositoryId;
use shoal_store::Write;

use crate::daemon::{Activity, UseRecords};

/// Nothing else records a use of the repository or a path inside it.
pub(super) struct Unused;

impl UseRecords for Unused {
    fn repository_in_use(&self, _: &Connection, _: &RepositoryId) -> Result<bool> {
        Ok(false)
    }

    fn repository_activity(&self, _: &Connection, _: &RepositoryId) -> Result<Activity> {
        Ok(Activity {
            checkout_leased: false,
            chats: false,
            launches: false,
            workspace_states: Default::default(),
        })
    }

    fn rebase_paths(&self, _: &Write<'_>, _: &RepositoryId, _: &Path, _: &Path) -> Result<()> {
        Ok(())
    }
}
