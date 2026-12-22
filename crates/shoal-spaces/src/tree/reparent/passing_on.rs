//! A move records that the requests at and below the moved space still go
//! up the tree they are in now, in the write that moves it. The work reads
//! permissions and the spaces above on other machines, so it runs after the
//! commit, and again after a restart until it ends.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    pub(crate) PassingOnKind(PassingOn) kind moved_requests {
        const REFERENCES: &'static [Reference<PassingOn>] = &[
            Reference::kind::<shoal_store::space_records::SpaceKind>("space",
                |passing| Some(Key::new(passing.space_id.as_str())),
                OnRemove::Cascade,
            ),
        ];

        fn key(passing: &PassingOn) -> Key {
            Key::new(passing.space_id.as_str())
        }

        fn space(passing: &PassingOn) -> Option<SpaceId> {
            Some(passing.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = PassingOnWriter;
    samples = tests::passing_on();
}

/// The requests of the moved space `space_id` and the spaces below it,
/// which its move `move_id` left to go up the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PassingOn {
    pub space_id: SpaceId,
    /// A later move of the same space replaces it, so the work of an
    /// earlier move that ends meanwhile leaves the later one's.
    move_id: String,
}

pub(crate) fn record(tx: &Write<'_>, space: &SpaceId) -> PassingOn {
    let passing = PassingOn {
        space_id: space.clone(),
        move_id: uuid::Uuid::new_v4().to_string(),
    };
    tx.put(&PassingOnWriter::new(), passing.clone());
    passing
}

pub(crate) fn end(tx: &Write<'_>, passing: &PassingOn) {
    let key = Key::new(passing.space_id.as_str());
    if (tx.state().get::<PassingOnKind>(&key)).is_some_and(|stored| stored == passing) {
        tx.remove(&PassingOnWriter::new(), &key);
    }
}

pub(crate) fn all(state: &State) -> Vec<PassingOn> {
    state.all::<PassingOnKind>().cloned().collect()
}

#[cfg(test)]
mod tests;
