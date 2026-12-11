//! What the store holds of a connected execution, which its decisions read
//! as [`Records`].
use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;

use crate::execution::recovery::{SavedValue, Stage};
use crate::executions::decide::{Records, SavedStop};

/// What the store holds of execution `id` of the space `space`. What only
/// the daemon keeps of it, the caller adds.
pub(super) fn recorded(db: &Read<'_>, id: &ExecutionId, space: &SpaceId) -> Result<Records> {
    let saved = crate::saved_agents::rows::of_execution(db.state(), id);
    Ok(Records {
        stop: crate::executions::stop_requests::get(db.state(), id),
        protection: crate::control::stops::get(db.state(), id),
        restart: (crate::restarts::record::under_way(db.state(), id)?)
            .map(|under_way| under_way.state),
        saved: saved.map_or(SavedStop::None, |(_, entry)| saved_stop(&entry.value)),
        space_number: shoal_store::spaces::number(db.state(), space),
        ..Records::default()
    })
}

/// What `saved` holds of a stop. Only a record at `stopped` shows the
/// wrapper paused: the daemon saves a `stopping` handoff before its stop,
/// which may never arrive, and a record from before stages may be either.
fn saved_stop(saved: &SavedValue) -> SavedStop {
    match saved {
        SavedValue::Stopped(record) if record.stage == Some(Stage::Stopped) => SavedStop::Paused,
        SavedValue::Stopped(_) => SavedStop::Handoff,
        SavedValue::LastSession(_) | SavedValue::Command(_) => SavedStop::None,
    }
}
