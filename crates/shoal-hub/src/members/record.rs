//! The hub's record of each member, which the hub's modules read and
//! change through this one.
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
    /// A machine of the hub, revoked or not.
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

/// The member that proves each key.
const BY_KEY: Index<HubMember> = Index {
    name: "by_key",
    key: |member| Some(Key::new(member.key.to_string())),
};

/// The member that holds each number.
const BY_NUMBER: Index<HubMember> = Index {
    name: "by_number",
    key: |member| (member.number).map(|number| Key::new(number.get().to_string())),
};

/// What the hub keeps of a member: its ID, number and key, what it
/// said of its battery and availability, and the rest.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct HubMember {
    pub id: MemberId,
    /// None once a member the hub revoked gave its number up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<MemberNumber>,
    #[serde(rename = "public_key")]
    pub key: PublicKey,
    /// Whether it has a battery; none before it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<bool>,
    #[serde(default)]
    pub availability: AvailabilitySetting,
    #[serde(flatten)]
    pub stored: StoredMember,
}

/// What the hub keeps of a member beside its ID, number, key and
/// what it said of its battery and availability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredMember {
    pub name: String,
    pub joined_at: UnixTime,
    /// The Shoal version it last connected with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// When its link last opened or ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<UnixTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<UnixTime>,
    /// When the hub first saw it there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub present_since: Option<UnixTime>,
    /// The drop of its link that the user last heard of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_alerted: Option<UnixTime>,
    /// When it went dark, while it stays dark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark_at: Option<UnixTime>,
    /// How long after it goes dark the hub takes its spaces over, as it
    /// last said; none before it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takeover_after_minutes: Option<u32>,
    /// The restart it announced, until its link opens again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<PlannedRestart>,
    /// Its refusals for its version that it answered with a proof of its
    /// key, until a link of it opens or their silence takes it dark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<ProvenRefusals>,
    /// The link of it the hub last registered, until that link ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<OpenLink>,
    /// Whether it hands its spaces over, as its user walked away or paused
    /// it, and has not come back since.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leaving: bool,
}

/// A link of a member that the hub registered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct OpenLink {
    /// Which link of the member it is, among those of the daemon run.
    pub token: u64,
    /// The daemon run that registered it. A link of an earlier run ended
    /// with that run, though nothing recorded its end.
    pub run: String,
}

impl StoredMember {
    /// A member named `name` that joined at `joined_at`.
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

/// Record the member `id`, which proves `key`, under `number`, if any.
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

/// The member `id`, revoked or not.
pub(crate) fn get<'a>(state: &'a State, id: &MemberId) -> Option<&'a HubMember> {
    state.get::<HubMemberKind>(&Key::new(id.as_str()))
}

/// Every member, revoked or not.
pub(crate) fn all(state: &State) -> impl Iterator<Item = &HubMember> {
    state.all::<HubMemberKind>()
}

/// What the hub keeps of the member `id`, none for no member.
pub(crate) fn stored<'a>(state: &'a State, id: &MemberId) -> Option<&'a StoredMember> {
    get(state, id).map(|member| &member.stored)
}

/// Whether a member proves `key`.
pub(crate) fn holds(state: &State, key: &PublicKey) -> bool {
    let holders = state.find::<HubMemberKind>(&BY_KEY, &Key::new(key.to_string()));
    holders.count() > 0
}

/// Change what the hub keeps of the member `id` as `change` does,
/// returning whether that changed it: never for no member.
pub(crate) fn update(
    tx: &Write<'_>,
    id: &MemberId,
    change: impl FnOnce(&mut StoredMember),
) -> Result<bool> {
    Ok(change_member(tx, id, |member| change(&mut member.stored)))
}

/// Change the member `id` as `change` does, returning whether that changed
/// it: never for no member.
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

/// Record what the machine `id` said of its battery and availability.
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

/// The smallest number no member holds.
pub(crate) fn smallest_free_number(state: &State) -> MemberNumber {
    MemberNumber::smallest_free(all(state).filter_map(|member| member.number))
}

/// Have the member `id` give its number up.
pub(crate) fn release_number(tx: &Write<'_>, id: &MemberId) {
    change_member(tx, id, |member| member.number = None);
}

#[cfg(test)]
mod tests;
