//! The spaces an agent ever started in, which the agent queue's ranking
//! reads without reading history.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// A space an agent started in, by the space.
    pub(crate) StartedKind(StartedSpace) kind started_spaces {
        fn key(started: &StartedSpace) -> Key {
            Key::new(started.space_id.as_str())
        }

        fn space(started: &StartedSpace) -> Option<SpaceId> {
            Some(started.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = StartedWriter;
    samples = tests::started();
}

/// A space an agent started in.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StartedSpace {
    space_id: SpaceId,
}

/// Whether an agent ever started in the space `id`.
pub fn agent_started(state: &State, id: &SpaceId) -> bool {
    state.get::<StartedKind>(&Key::new(id.as_str())).is_some()
}

/// Record that an agent started in the space `id`.
pub(super) fn mark(tx: &Write<'_>, id: &SpaceId) {
    let started = StartedSpace {
        space_id: id.clone(),
    };
    tx.put(&StartedWriter::new(), started);
}

/// Forget that an agent started in the gone space `id`, as its events are
/// forgotten, unless it came back since.
pub(super) fn forget(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    let back = shoal_store::exists(
        tx,
        "SELECT 1 FROM spaces WHERE id=?1 UNION SELECT 1 FROM removed_spaces WHERE space_id=?1",
        [id],
    )?;
    if !back {
        tx.remove(&StartedWriter::new(), &Key::new(id.as_str()));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
