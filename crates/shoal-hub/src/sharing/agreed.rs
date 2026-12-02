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
    let mut statement = tx.prepare("SELECT key, value, record FROM shared_items WHERE kind=?1")?;
    let rows = statement.query_map([S::NAME], |row| {
        let agreement = row.get::<_, Json<AgreementRecord>>(2)?.into_inner();
        Ok((row.get(0)?, row.get(1)?, agreement))
    })?;
    let mut agreed = Agreed::<S>::new();
    for row in rows {
        let (key, value, agreement) = row?;
        if &agreement.hub_key != hub {
            continue;
        }
        let copy = values::copy::<S>((key, value, agreement.revision))?;
        agreed.insert(copy.key.clone(), copy);
    }
    Ok(agreed)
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
