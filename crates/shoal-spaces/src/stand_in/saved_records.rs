//! The saved agents of spaces, for the tests whose spaces saved none.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;
use shoal_core::execution::recovery::SavedFile;
use shoal_ids::space_ids::SpaceId;
use shoal_store::among::Among;

use crate::daemon::SavedRecords;

/// Spaces that saved no agent.
pub(crate) struct Unsaved;

impl SavedRecords for Unsaved {
    fn of_space(&self, _: &Connection, _: &SpaceId) -> Result<Vec<SavedFile>> {
        Ok(Vec::new())
    }

    fn of_spaces(&self, _: &Connection, _: &Among) -> Result<HashMap<SpaceId, Vec<SavedFile>>> {
        Ok(HashMap::new())
    }

    fn by_space(&self, _: &Connection) -> Result<HashMap<SpaceId, Vec<SavedFile>>> {
        Ok(HashMap::new())
    }
}
