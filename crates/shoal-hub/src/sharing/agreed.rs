//! The copy of each shared item a machine last agreed on with its hub.
//! Copies agreed with another hub count as none.
use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_protocol::hub::PublicKey;
use shoal_store::Write;
use shoal_store::records::Json;

use super::{Agreed, Copy, Kind, values};

shoal_store::stored_record! {
    /// The hub a machine agreed a shared item's copy with, and the copy's
    /// revision there.
    AgreementRecord(Agreement) in shared_items.record;
    schema = crate::SCHEMA;
    samples = vec![Agreement {
        hub_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".parse().unwrap(),
        revision: 4,
    }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Agreement {
    hub_key: PublicKey,
    revision: i64,
}

/// The copies of `S` agreed with the hub whose key is `hub`, by key.
pub(super) fn load<S: Kind>(tx: &Connection, hub: &PublicKey) -> Result<Agreed<S>> {
    let mut agreed = Agreed::<S>::new();
    for columns in agreed_with(agreements(tx, S::NAME)?, hub) {
        let copy = values::copy::<S>(columns)?;
        agreed.insert(copy.key.clone(), copy);
    }
    Ok(agreed)
}

/// A copy's key and value, with the agreement a machine made on it.
type AgreedRow<V> = (String, V, Agreement);

/// Each copy of the kind `kind` a machine agreed on, with its agreement.
fn agreements(
    tx: &Connection,
    kind: &str,
) -> Result<Vec<AgreedRow<Option<Json<values::SharedValueRecord>>>>> {
    let mut statement = tx.prepare("SELECT key, value, record FROM shared_items WHERE kind=?1")?;
    let rows = statement.query_map([kind], |row| {
        let agreement = row.get::<_, Json<AgreementRecord>>(2)?.into_inner();
        Ok((row.get(0)?, row.get(1)?, agreement))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The copies of `rows` agreed with the hub whose key is `hub`, each with
/// its revision there.
fn agreed_with<V>(rows: Vec<AgreedRow<V>>, hub: &PublicKey) -> Vec<(String, V, i64)> {
    (rows.into_iter())
        .filter(|(_, _, agreement)| &agreement.hub_key == hub)
        .map(|(key, value, agreement)| (key, value, agreement.revision))
        .collect()
}

/// Record `copies` of `S` as agreed with the hub whose key is `hub`.
pub(super) fn record<S: Kind>(tx: &Write<'_>, hub: &PublicKey, copies: &[Copy<S>]) -> Result<()> {
    for copy in copies {
        let agreement = Agreement {
            hub_key: hub.clone(),
            revision: copy.revision,
        };
        tx.execute(
            "INSERT OR REPLACE INTO shared_items(kind, key, value, record) VALUES (?1,?2,?3,?4)",
            params![
                S::NAME,
                copy.key.to_string(),
                values::encode::<S>(copy.value.as_ref()),
                Json::<AgreementRecord>::new(agreement)
            ],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
