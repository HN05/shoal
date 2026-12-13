//! The hub records which settings each machine fetched, never the values.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::{
    hub::{Fetched, FetchedFrom},
    time::UnixTime,
};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, State, Write};

use crate::members::record::HubMemberKind;
use crate::members::{self, record::StoredMember};

pub struct Fetch {
    pub requester: MemberId,
    pub machine: MemberId,
    pub setting: String,
    pub at: UnixTime,
}

shoal_store::stored_record! {
    pub(crate) FetchKind(StoredFetch) kind hub_value_fetches {
        const REFERENCES: &'static [Reference<StoredFetch>] = &[
            Reference::kind::<HubMemberKind>(
                "requester",
                |fetch| Some(Key::new(fetch.requester.as_str())),
                OnRemove::Refuse,
            ),
            Reference::kind::<HubMemberKind>(
                "machine",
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

pub(crate) const BY_REQUESTER: Index<StoredFetch> = Index {
    name: "by_requester",
    key: |fetch| Some(Key::new(fetch.requester.as_str())),
};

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

fn fetch_key(requester: &MemberId, machine: &MemberId, setting: &str) -> Key {
    Key::of(&[requester.as_str(), machine.as_str(), setting])
}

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

pub fn of(state: &State, requester: &MemberId) -> Vec<Fetched> {
    let rows = fetches(state, &BY_REQUESTER, requester);
    fetched(named(state, rows, |(_, machine)| machine))
}

pub fn from(state: &State, machine: &MemberId) -> Vec<FetchedFrom> {
    let rows = fetches(state, &BY_MACHINE, machine);
    fetched_from(named(state, rows, |(requester, _)| requester))
}

fn named(
    state: &State,
    rows: Vec<Row>,
    other: impl Fn(&(MemberId, MemberId)) -> &MemberId,
) -> Vec<Named> {
    let named = rows.into_iter().map(|(setting, members, stored)| {
        let member = members::record::stored(state, other(&members)).cloned();
        (setting, member, stored)
    });
    named.collect()
}

type Named = (String, Option<StoredMember>, StoredFetch);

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

pub(crate) type Row = (String, (MemberId, MemberId), StoredFetch);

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
