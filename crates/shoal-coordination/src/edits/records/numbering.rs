//! The numbering of each space's edits: a counter record per space of the
//! last number its edits took.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::subscriptions::changes::Affected;
use shoal_store::{Key, State, Write};

shoal_store::stored_record! {
    /// The last number a space's edits took, which outlasts the space's
    /// record while its edits do.
    pub(crate) NumberingKind(StoredNumbering) kind space_change_numbers {
        fn key(numbering: &StoredNumbering) -> Key {
            Key::new(numbering.space_id.as_str())
        }

        fn space(numbering: &StoredNumbering) -> Option<SpaceId> {
            Some(numbering.space_id.clone())
        }

        fn affects(_state: &State, _numbering: &StoredNumbering) -> Vec<Affected> {
            Vec::new()
        }
    }
    schema = crate::SCHEMA;
    writer = NumberingWriter;
    samples = vec![StoredNumbering { space_id: "work".into(), last: 12 }];
}

/// What a space's edit numbering keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredNumbering {
    space_id: SpaceId,
    last: u32,
}

/// Take the next `count` numbers of the space `space`'s edits, which no
/// edit took; the first of them.
pub(super) fn reserve(tx: &Write<'_>, space: &SpaceId, count: u32) -> u32 {
    let state = tx.state();
    let last = state.get::<NumberingKind>(&Key::new(space.as_str()));
    let first = last.map_or(1, |last| last.last + 1);
    let numbering = StoredNumbering {
        space_id: space.clone(),
        last: first + count - 1,
    };
    tx.put(&NumberingWriter::new(), numbering);
    first
}

/// Drop the numbering of the space `space`, once it has no edit left.
pub(super) fn forget(tx: &Write<'_>, space: &SpaceId) {
    tx.remove(&NumberingWriter::new(), &Key::new(space.as_str()));
}
