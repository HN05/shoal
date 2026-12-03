//! The stopped agents a removal record keeps.
use super::{SavedEntry, SavedValue, StoppedAgent};

/// The stopped agents `entries` keep, for a removal record. Their wrappers
/// have exited, so none waits to restore them, and the restored workspace
/// waits for `shoal resume` to restore them.
pub fn stopped_agents(entries: &[SavedEntry]) -> Vec<StoppedAgent> {
    (entries.iter())
        .filter_map(|entry| match &entry.value {
            SavedValue::Stopped(record) => Some(StoppedAgent {
                execution: entry.execution.clone(),
                record: shoal_protocol::executions::Record {
                    waiting: None,
                    ..(**record).clone()
                },
                stopped_at: entry.saved_at,
            }),
            _ => None,
        })
        .collect()
}
