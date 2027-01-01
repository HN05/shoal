use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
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

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StartedSpace {
    space_id: SpaceId,
}

pub fn agent_started(state: &State, id: &SpaceId) -> bool {
    state.get::<StartedKind>(&Key::new(id.as_str())).is_some()
}

pub(super) fn mark(tx: &Write<'_>, id: &SpaceId) {
    let started = StartedSpace {
        space_id: id.clone(),
    };
    tx.put(&StartedWriter::new(), started);
}

pub(super) fn forget(tx: &Write<'_>, id: &SpaceId) {
    tx.remove(&StartedWriter::new(), &Key::new(id.as_str()));
}

#[cfg(test)]
mod tests;
