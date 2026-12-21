use std::path::PathBuf;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Read, Write};

use crate::daemon::AlertRecords;

pub(crate) struct Unread;

impl AlertRecords for Unread {
    fn hand_alerts_to_user(&self, _: &Write<'_>, _: &SpaceId) -> Result<Option<i64>> {
        Ok(Default::default())
    }

    fn ensure_holders_fit(&self, _: &Read<'_>, _: &[PathBuf]) -> Result<()> {
        Ok(())
    }
}
