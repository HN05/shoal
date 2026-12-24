use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{PublicKey, availability::AvailabilitySetting};
use shoal_store::kinds::Index;
use shoal_store::{Key, State, Write};

use crate::{
    packages::dark::{PlannedRestart, ProvenRefusals},
    time::UnixTime,
};

shoal_store::stored_record! {
    pub(crate) HubMemberKind(HubMember) kind hub_members {
        const UNIQUE: &'static [Index<HubMember>] = &[BY_KEY, BY_NUMBER];

        fn key(member: &HubMember) -> Key {
            Key::new(member.id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = HubMemberWriter;
    samples = tests::members();
}

const BY_KEY: Index<HubMember> = Index {
    name: "by_key",
    key: |member| Some(Key::new(member.key.to_string())),
};

const BY_NUMBER: Index<HubMember> = Index {
    name: "by_number",
    key: |member| (member.number).map(|number| Key::new(number.get().to_string())),
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct HubMember {
    pub id: MemberId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<MemberNumber>,
    #[serde(rename = "public_key")]
    pub key: PublicKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<bool>,
    #[serde(default)]
    pub availability: AvailabilitySetting,
    #[serde(flatten)]
    pub stored: StoredMember,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredMember {
    pub name: String,
    pub joined_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub present_since: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_alerted: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark_at: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takeover_after_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<PlannedRestart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<ProvenRefusals>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<OpenLink>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leaving: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct OpenLink {
    pub token: u64,
    /// A link of an earlier run ended with that run, though nothing recorded its end.
    pub run: String,
}

impl StoredMember {
    pub fn new(name: &str, joined_at: UnixTime) -> Self {
        Self {
            name: name.to_owned(),
            joined_at,
            version: None,
            last_seen: None,
            revoked_at: None,
            present_since: None,
            drop_alerted: None,
            dark_at: None,
            takeover_after_minutes: None,
            restart: None,
            refused: None,
            link: None,
            leaving: false,
        }
    }
}

pub(crate) fn insert(
    tx: &Write<'_>,
    (id, number): (&MemberId, Option<MemberNumber>),
    key: &PublicKey,
    stored: StoredMember,
) {
    let member = HubMember {
        id: id.clone(),
        number,
        key: key.clone(),
        battery: None,
        availability: AvailabilitySetting::default(),
        stored,
    };
    tx.put(&HubMemberWriter::new(), member);
}

pub(crate) fn get<'a>(state: &'a State, id: &MemberId) -> Option<&'a HubMember> {
    state.get::<HubMemberKind>(&Key::new(id.as_str()))
}

pub(crate) fn all(state: &State) -> impl Iterator<Item = &HubMember> {
    state.all::<HubMemberKind>()
}

pub(crate) fn stored<'a>(state: &'a State, id: &MemberId) -> Option<&'a StoredMember> {
    get(state, id).map(|member| &member.stored)
}

pub(crate) fn holds(state: &State, key: &PublicKey) -> bool {
    holder(state, key).is_some()
}

pub(crate) fn holder<'a>(state: &'a State, key: &PublicKey) -> Option<&'a HubMember> {
    (state.find::<HubMemberKind>(&BY_KEY, &Key::new(key.to_string()))).next()
}

pub(crate) fn update(
    tx: &Write<'_>,
    id: &MemberId,
    change: impl FnOnce(&mut StoredMember),
) -> Result<bool> {
    Ok(change_member(tx, id, |member| change(&mut member.stored)))
}

fn change_member(tx: &Write<'_>, id: &MemberId, change: impl FnOnce(&mut HubMember)) -> bool {
    let Some(before) = get(&tx.state(), id).cloned() else {
        return false;
    };
    let mut after = before.clone();
    change(&mut after);
    let changed = (after.stored != before.stored)
        || (after.number, after.battery, after.availability)
            != (before.number, before.battery, before.availability);
    if changed {
        tx.put(&HubMemberWriter::new(), after);
    }
    changed
}

pub(crate) fn describe(
    tx: &Write<'_>,
    id: &MemberId,
    battery: bool,
    availability: AvailabilitySetting,
) {
    change_member(tx, id, |member| {
        member.battery = Some(battery);
        member.availability = availability;
    });
}

pub(crate) fn smallest_free_number(state: &State) -> MemberNumber {
    MemberNumber::smallest_free(all(state).filter_map(|member| member.number))
}

pub(crate) fn release_number(tx: &Write<'_>, id: &MemberId) {
    change_member(tx, id, |member| member.number = None);
}

#[cfg(test)]
mod tests;
