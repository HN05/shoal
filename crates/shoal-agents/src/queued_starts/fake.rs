use anyhow::Result;
use shoal_ids::queue_entry_ids::QueueEntryId;
use std::{collections::BTreeMap, sync::Mutex};

use crate::queue::Start;

pub static STARTED: Mutex<Vec<(QueueEntryId, BTreeMap<String, String>)>> = Mutex::new(Vec::new());

pub fn start(start: &Start) -> Result<()> {
    STARTED
        .lock()
        .unwrap()
        .push((start.id.clone(), start.env.clone()));
    Ok(())
}
