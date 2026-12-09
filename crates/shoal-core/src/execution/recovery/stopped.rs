use super::{SavedEntry, SavedValue, StoppedAgent};

/// Their wrappers have exited, so none waits to restore them, and the restored
/// workspace waits for `shoal resume` to restore them.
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
