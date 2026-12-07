//! The hub's copies of the shared items of a kind.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use shoal_protocol::hub::sharing;

use super::{
    Copy, Edit, Kind,
    values::{self, SharedValue},
};

shoal_store::stored_record! {
    /// The hub's copy of a shared item, a removed one's without a value.
    pub(crate) HubCopyKind(HubCopy) kind hub_shared_items {
        const UNIQUE: &'static [Index<HubCopy>] = &[BY_REVISION];
        const INDEXES: &'static [Index<HubCopy>] = &[BY_KIND];

        fn key(copy: &HubCopy) -> Key {
            Key::of(&[&copy.kind, &copy.key])
        }
    }
    schema = crate::SCHEMA;
    writer = HubCopyWriter;
    samples = tests::copies();
}

/// The copy each revision names, of which there is one.
const BY_REVISION: Index<HubCopy> = Index {
    name: "by_revision",
    key: |copy| Some(Key::new(copy.revision.to_string())),
};

/// The copies of each kind of shared item.
const BY_KIND: Index<HubCopy> = Index {
    name: "by_kind",
    key: |copy| Some(Key::new(copy.kind.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct HubCopy {
    kind: String,
    key: String,
    value: Option<SharedValue>,
    revision: i64,
}

/// Keep each of `edits` that changes an item's copy as its copy now,
/// returning the copies it changed.
pub(crate) fn record<S: Kind>(tx: &Write<'_>, edits: Vec<Edit<S>>) -> Result<Vec<Copy<S>>> {
    let mut changed = Vec::new();
    for sharing::Edit { key, value } in edits {
        let state = tx.state();
        let text = key.to_string();
        let current = state.get::<HubCopyKind>(&Key::of(&[S::NAME, &text]));
        let current = current
            .map(|current| values::decode::<S>(current.value.as_ref()))
            .transpose()?;
        if current.is_some_and(|current| current == value) {
            continue;
        }
        let latest = state.all::<HubCopyKind>().map(|copy| copy.revision).max();
        let revision = latest.unwrap_or(0) + 1;
        let copy = HubCopy {
            kind: S::NAME.to_owned(),
            key: text,
            value: values::encode::<S>(value.as_ref()),
            revision,
        };
        tx.put(&HubCopyWriter::new(), copy);
        changed.push(sharing::Copy {
            key,
            value,
            revision,
        });
    }
    Ok(changed)
}

/// The hub's copy of every shared item of `S`, a removed one's without a
/// value.
pub(crate) fn list<S: Kind>(state: &State) -> Result<Vec<Copy<S>>> {
    let mut stored: Vec<_> = state
        .find::<HubCopyKind>(&BY_KIND, &Key::new(S::NAME))
        .collect();
    stored.sort_by(|a, b| a.key.cmp(&b.key));
    (stored.into_iter())
        .map(|copy| values::copy::<S>(&copy.key, copy.value.as_ref(), copy.revision))
        .collect()
}

#[cfg(test)]
mod tests;
