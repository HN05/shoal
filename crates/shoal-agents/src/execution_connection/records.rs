//! What the store holds of a connected execution, which its decisions read
//! as [`Records`].
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::execution_ids::ExecutionId;

use crate::execution::recovery::SavedValue;
use crate::executions::decide::Records;

/// What the store holds of execution `id`. What only the daemon keeps of
/// it, the caller adds.
pub(super) fn recorded(db: &Connection, id: &ExecutionId) -> Result<Records> {
    let saved = crate::saved_agents::rows::of_execution(db, id)?;
    Ok(Records {
        stop: crate::executions::stop_requests::get(db, id)?,
        protection: crate::control::stops::get(db, id)?,
        restart: (crate::restarts::record::under_way(db, id)?).map(|under_way| under_way.state),
        saved_stopped: saved
            .is_some_and(|(_, entry)| matches!(entry.value, SavedValue::Stopped(_))),
        ..Records::default()
    })
}
