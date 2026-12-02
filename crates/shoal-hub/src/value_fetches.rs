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

use crate::members::{self, record::StoredMember};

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
    Ok(fetched(named(tx, rows, |(_, machine)| machine)?))
}

/// The settings the machines the hub has not revoked fetched from
/// `machine`'s commands, each with the machine that asked, by setting.
pub fn from(tx: &Connection, machine: &MemberId) -> Result<Vec<FetchedFrom>> {
    let rows = fetches(tx, "machine", machine)?;
    Ok(fetched_from(named(tx, rows, |(requester, _)| requester)?))
}

/// Each fetch's setting, what the hub keeps of the machine `other` picks
/// of its requester and machine, none for no member, and when it happened.
fn named(
    tx: &Connection,
    rows: Vec<Row>,
    other: impl Fn(&(MemberId, MemberId)) -> &MemberId,
) -> Result<Vec<Named>> {
    let named = rows.into_iter().map(|(setting, members, stored)| {
        let member = members::record::stored(tx, other(&members))?;
        Ok((setting, member, stored))
    });
    named.collect()
}

/// A fetch's setting, what the hub keeps of the other machine, and when it
/// happened.
type Named = (String, Option<StoredMember>, StoredFetch);

/// The fetches of `rows` from the machines the hub knows, by setting.
fn fetched(rows: Vec<Named>) -> Vec<Fetched> {
    let mut fetched: Vec<_> = (rows.into_iter())
        .filter_map(|(setting, machine, stored)| {
            Some(Fetched {
                setting,
                machine: machine?.name,
                last_at: stored.last_at,
            })
        })
        .collect();
    fetched.sort_by(|a, b| (&a.setting, &a.machine).cmp(&(&b.setting, &b.machine)));
    fetched
}

/// The fetches of `rows` by the machines the hub has not revoked, by
/// setting.
fn fetched_from(rows: Vec<Named>) -> Vec<FetchedFrom> {
    let mut fetched: Vec<_> = (rows.into_iter())
        .filter_map(|(setting, requester, stored)| {
            let requester = requester.filter(|requester| requester.revoked_at.is_none())?;
            Some(FetchedFrom {
                setting,
                requester: requester.name,
                last_at: stored.last_at,
            })
        })
        .collect();
    fetched.sort_by(|a, b| (&a.setting, &a.requester).cmp(&(&b.setting, &b.requester)));
    fetched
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

#[cfg(test)]
mod tests;
