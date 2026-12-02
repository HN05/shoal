//! The hub's records of the settings each machine fetched from another's
//! command, never the values.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{Fetched, FetchedFrom},
    time::UnixTime,
};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::members;

/// A machine's fetch of a setting's value from the machine `machine`.
pub struct Fetch {
    pub requester: MemberId,
    pub machine: MemberId,
    pub setting: String,
    pub at: UnixTime,
}

shoal_store::stored_record! {
    /// When a machine first and last fetched a setting from another's
    /// command.
    FetchRecord(StoredFetch) in hub_value_fetches.record;
    schema = crate::SCHEMA;
    samples = vec![StoredFetch {
        first_at: UnixTime::from_seconds(1_700_000_000),
        last_at: UnixTime::from_seconds(1_700_000_600),
    }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredFetch {
    first_at: UnixTime,
    last_at: UnixTime,
}

/// Record `fetch`, keeping when the requester first and last fetched the
/// setting from that machine.
pub fn record(tx: &Write<'_>, fetch: &Fetch) -> Result<()> {
    let key = params![fetch.requester, fetch.machine, fetch.setting];
    let first: Option<Json<FetchRecord>> = tx
        .query_row(
            "SELECT record FROM hub_value_fetches WHERE requester=?1 AND machine=?2 AND setting=?3",
            key,
            |row| row.get(0),
        )
        .optional()?;
    let stored = StoredFetch {
        first_at: first.map_or(fetch.at, |first| first.into_inner().first_at),
        last_at: fetch.at,
    };
    tx.execute(
        "INSERT OR REPLACE INTO hub_value_fetches(requester,machine,setting,record)
            VALUES (?1,?2,?3,?4)",
        params![
            fetch.requester,
            fetch.machine,
            fetch.setting,
            Json::<FetchRecord>::new(stored)
        ],
    )?;
    Ok(())
}

/// The settings `requester` fetched, each from the machine that ran its
/// command, by setting.
pub fn of(tx: &Connection, requester: &MemberId) -> Result<Vec<Fetched>> {
    let rows = fetches(tx, "requester", requester)?;
    let mut fetched = Vec::new();
    for (setting, (_, machine), stored) in rows {
        if let Some(machine) = members::record::stored(tx, &machine)? {
            fetched.push(Fetched {
                setting,
                machine: machine.name,
                last_at: stored.last_at,
            });
        }
    }
    fetched.sort_by(|a, b| (&a.setting, &a.machine).cmp(&(&b.setting, &b.machine)));
    Ok(fetched)
}

/// The settings the machines the hub has not revoked fetched from
/// `machine`'s commands, each with the machine that asked, by setting.
pub fn from(tx: &Connection, machine: &MemberId) -> Result<Vec<FetchedFrom>> {
    let rows = fetches(tx, "machine", machine)?;
    let mut fetched = Vec::new();
    for (setting, (requester, _), stored) in rows {
        let requester = members::record::stored(tx, &requester)?;
        if let Some(requester) = requester.filter(|requester| requester.revoked_at.is_none()) {
            fetched.push(FetchedFrom {
                setting,
                requester: requester.name,
                last_at: stored.last_at,
            });
        }
    }
    fetched.sort_by(|a, b| (&a.setting, &a.requester).cmp(&(&b.setting, &b.requester)));
    Ok(fetched)
}

/// A fetch's setting, its requester and machine, and when it happened.
type Row = (String, (MemberId, MemberId), StoredFetch);

/// The fetches whose `column`, the requester or the machine, is `member`.
fn fetches(tx: &Connection, column: &str, member: &MemberId) -> Result<Vec<Row>> {
    let mut statement = tx.prepare(&format!(
        "SELECT setting, requester, machine, record FROM hub_value_fetches WHERE {column}=?1"
    ))?;
    let rows = statement.query_map([member], |row| {
        let stored = row.get::<_, Json<FetchRecord>>(3)?.into_inner();
        Ok((row.get(0)?, (row.get(1)?, row.get(2)?), stored))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
