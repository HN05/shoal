//! The hub's records of the settings each machine fetched from another's
//! command, never the values.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{Fetched, FetchedFrom},
    time::UnixTime,
};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, Read, State, Write};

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
    pub(crate) FetchKind(StoredFetch) kind hub_value_fetches {
        const REFERENCES: &'static [Reference<StoredFetch>] = &[
            Reference::table(
                "requester",
                ("hub_members", "id"),
                |fetch| Some(Key::new(fetch.requester.as_str())),
                OnRemove::Refuse,
            ),
            Reference::table(
                "machine",
                ("hub_members", "id"),
                |fetch| Some(Key::new(fetch.machine.as_str())),
                OnRemove::Refuse,
            ),
        ];
        const INDEXES: &'static [Index<StoredFetch>] = &[BY_REQUESTER, BY_MACHINE];

        fn key(fetch: &StoredFetch) -> Key {
            fetch_key(&fetch.requester, &fetch.machine, &fetch.setting)
        }
    }
    schema = crate::SCHEMA;
    writer = FetchWriter;
    samples = vec![StoredFetch {
        requester: MemberId::from("laptop".to_owned()),
        machine: MemberId::from("desk".to_owned()),
        setting: "forge.token".to_owned(),
        first_at: UnixTime::from_seconds(1_700_000_000),
        last_at: UnixTime::from_seconds(1_700_000_600),
    }];
}

/// The fetches of each requester.
pub(crate) const BY_REQUESTER: Index<StoredFetch> = Index {
    name: "by_requester",
    key: |fetch| Some(Key::new(fetch.requester.as_str())),
};

/// The fetches from each machine's commands.
const BY_MACHINE: Index<StoredFetch> = Index {
    name: "by_machine",
    key: |fetch| Some(Key::new(fetch.machine.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredFetch {
    requester: MemberId,
    machine: MemberId,
    setting: String,
    first_at: UnixTime,
    last_at: UnixTime,
}

/// The key of `requester`'s fetches of `setting` from `machine`.
fn fetch_key(requester: &MemberId, machine: &MemberId, setting: &str) -> Key {
    Key::of(&[requester.as_str(), machine.as_str(), setting])
}

/// Record `fetch`, keeping when the requester first and last fetched the
/// setting from that machine.
pub fn record(tx: &Write<'_>, fetch: &Fetch) -> Result<()> {
    let state = tx.state();
    let key = fetch_key(&fetch.requester, &fetch.machine, &fetch.setting);
    let first = state.get::<FetchKind>(&key).map(|first| first.first_at);
    let stored = StoredFetch {
        requester: fetch.requester.clone(),
        machine: fetch.machine.clone(),
        setting: fetch.setting.clone(),
        first_at: first.unwrap_or(fetch.at),
        last_at: fetch.at,
    };
    tx.put(&FetchWriter::new(), stored);
    Ok(())
}

/// The settings `requester` fetched, each from the machine that ran its
/// command, by setting.
pub fn of(read: &Read<'_>, requester: &MemberId) -> Result<Vec<Fetched>> {
    let rows = fetches(read.state(), &BY_REQUESTER, requester);
    Ok(fetched(named(read, rows, |(_, machine)| machine)?))
}

/// The settings the machines the hub has not revoked fetched from
/// `machine`'s commands, each with the machine that asked, by setting.
pub fn from(read: &Read<'_>, machine: &MemberId) -> Result<Vec<FetchedFrom>> {
    let rows = fetches(read.state(), &BY_MACHINE, machine);
    Ok(fetched_from(named(read, rows, |(requester, _)| requester)?))
}

/// Each fetch's setting, what the hub keeps of the machine `other` picks
/// of its requester and machine, none for no member, and when it happened.
fn named(
    read: &Read<'_>,
    rows: Vec<Row>,
    other: impl Fn(&(MemberId, MemberId)) -> &MemberId,
) -> Result<Vec<Named>> {
    let named = rows.into_iter().map(|(setting, members, stored)| {
        let member = members::record::stored(read, other(&members))?;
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
pub(crate) type Row = (String, (MemberId, MemberId), StoredFetch);

/// The fetches `index`, by requester or by machine, maps to `member`.
pub(crate) fn fetches(state: &State, index: &Index<StoredFetch>, member: &MemberId) -> Vec<Row> {
    (state.find::<FetchKind>(index, &Key::new(member.as_str())))
        .map(|fetch| {
            let members = (fetch.requester.clone(), fetch.machine.clone());
            (fetch.setting.clone(), members, fetch.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests;
