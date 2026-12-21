use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::model::{HoldPlacer, SpaceHold};
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) HoldKind(StoredHold) kind space_holds {
        const REFERENCES: &'static [Reference<StoredHold>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>("space",
            |hold| Some(Key::new(hold.space_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredHold>] = &[BY_SPACE];

        fn key(hold: &StoredHold) -> Key {
            key(&hold.space_id, &hold.name)
        }

        fn space(hold: &StoredHold) -> Option<SpaceId> {
            Some(hold.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = HoldWriter;
    samples = tests::holds();
}

const BY_SPACE: Index<StoredHold> = Index {
    name: "by_space",
    key: |hold| Some(Key::new(hold.space_id.as_str())),
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredHold {
    space_id: SpaceId,
    name: String,
    placed_by: HoldPlacer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    created_at: UnixTime,
}

impl StoredHold {
    fn hold(&self) -> SpaceHold {
        SpaceHold {
            space_id: self.space_id.clone(),
            name: self.name.clone(),
            reason: self.reason.clone(),
            created_at: self.created_at,
            placed_by: self.placed_by,
        }
    }
}

fn key(id: &SpaceId, name: &str) -> Key {
    Key::of(&[id.as_str(), name])
}

pub(super) fn insert(
    db: &Write<'_>,
    id: &SpaceId,
    name: &str,
    reason: Option<&str>,
    placed_by: HoldPlacer,
) {
    if hold(&db.state(), id, name).is_some() {
        return;
    }
    let record = StoredHold {
        space_id: id.clone(),
        name: name.to_owned(),
        placed_by,
        reason: reason.map(str::to_owned),
        created_at: UnixTime::now(),
    };
    db.put(&HoldWriter::new(), record);
}

pub(super) fn delete(db: &Write<'_>, id: &SpaceId, name: &str) {
    db.remove(&HoldWriter::new(), &key(id, name));
}

pub(super) fn hold(state: &State, id: &SpaceId, name: &str) -> Option<SpaceHold> {
    let hold = state.get::<HoldKind>(&key(id, name))?;
    Some(hold.hold())
}

pub(super) fn list(state: &State, id: &SpaceId) -> Vec<SpaceHold> {
    let mut holds: Vec<_> = (state.find::<HoldKind>(&BY_SPACE, &Key::new(id.as_str())))
        .map(StoredHold::hold)
        .collect();
    holds.sort_by(|a, b| a.name.cmp(&b.name));
    holds
}

#[cfg(test)]
mod tests;
