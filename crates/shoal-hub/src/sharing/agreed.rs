//! The copy of each shared item a machine last agreed on with its hub.
//! Copies agreed with another hub count as none.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::hub::PublicKey;
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use super::{Agreed, Copy, Kind, values};
use values::SharedValue;

shoal_store::stored_record! {
    /// The copy of a shared item a machine agreed on, with the hub it
    /// agreed with and the copy's revision there.
    pub(crate) AgreedKind(AgreedCopy) kind shared_items {
        const INDEXES: &'static [Index<AgreedCopy>] = &[BY_KIND];

        fn key(copy: &AgreedCopy) -> Key {
            Key::of(&[&copy.kind, &copy.key])
        }
    }
    schema = crate::SCHEMA;
    writer = AgreedWriter;
    samples = tests::agreed();
}

/// The agreed copies of each kind of shared item.
const BY_KIND: Index<AgreedCopy> = Index {
    name: "by_kind",
    key: |copy| Some(Key::new(copy.kind.as_str())),
};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct AgreedCopy {
    kind: String,
    key: String,
    value: Option<SharedValue>,
    #[serde(flatten)]
    agreement: Agreement,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct Agreement {
    hub_key: PublicKey,
    revision: i64,
}

/// The copies of `S` agreed with the hub whose key is `hub`, by key.
pub(super) fn load<S: Kind>(state: &State, hub: &PublicKey) -> Result<Agreed<S>> {
    let mut agreed = Agreed::<S>::new();
    for (key, value, revision) in agreed_with(agreements(state, S::NAME), hub) {
        let copy = values::copy::<S>(key, value, revision)?;
        agreed.insert(copy.key.clone(), copy);
    }
    Ok(agreed)
}

/// A copy's key and value, with the agreement a machine made on it.
type AgreedRow<'s, V> = (&'s str, V, &'s Agreement);

/// Each copy of the kind `kind` a machine agreed on, with its agreement.
fn agreements<'s>(state: &'s State, kind: &str) -> Vec<AgreedRow<'s, Option<&'s SharedValue>>> {
    (state.find::<AgreedKind>(&BY_KIND, &Key::new(kind)))
        .map(|copy| (copy.key.as_str(), copy.value.as_ref(), &copy.agreement))
        .collect()
}

/// The copies of `rows` agreed with the hub whose key is `hub`, each with
/// its revision there.
fn agreed_with<'s, V>(rows: Vec<AgreedRow<'s, V>>, hub: &PublicKey) -> Vec<(&'s str, V, i64)> {
    (rows.into_iter())
        .filter(|(_, _, agreement)| &agreement.hub_key == hub)
        .map(|(key, value, agreement)| (key, value, agreement.revision))
        .collect()
}

/// Record `copies` of `S` as agreed with the hub whose key is `hub`.
pub(super) fn record<S: Kind>(tx: &Write<'_>, hub: &PublicKey, copies: &[Copy<S>]) {
    for copy in copies {
        let agreed = AgreedCopy {
            kind: S::NAME.to_owned(),
            key: copy.key.to_string(),
            value: values::encode::<S>(copy.value.as_ref()),
            agreement: Agreement {
                hub_key: hub.clone(),
                revision: copy.revision,
            },
        };
        tx.put(&AgreedWriter::new(), agreed);
    }
}

#[cfg(test)]
mod tests;
