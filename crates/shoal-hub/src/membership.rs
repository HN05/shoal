use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{Membership, PublicKey, Route};
use shoal_store::{Key, State, Write};

use crate::identity::KeyPair;
use crate::time::UnixTime;

shoal_store::stored_record! {
    pub(crate) MembershipKind(StoredMembership) kind hub_membership {
        fn key(_: &StoredMembership) -> Key {
            Key::new(MEMBERSHIP)
        }
    }
    schema = crate::SCHEMA;
    writer = MembershipWriter;
    samples = tests::memberships();
}

const MEMBERSHIP: &str = "membership";

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredMembership {
    member: MemberId,
    number: MemberNumber,
    name: String,
    joined_at: UnixTime,
    #[schemars(with = "String")]
    key: KeyPair,
    hub_key: PublicKey,
    through: Route,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    revoked: bool,
    /// Renames on other links than this one leave the name alone.
    name_link: Option<i64>,
    #[serde(default)]
    name_revision: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hub_restarting_since: Option<UnixTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    pub membership: Membership,
    pub key: KeyPair,
    pub hub_key: PublicKey,
    pub revoked: bool,
}

pub fn load(state: &State) -> Option<Joined> {
    let stored = state.get::<MembershipKind>(&Key::new(MEMBERSHIP))?;
    Some(Joined {
        membership: Membership {
            member: stored.member.clone(),
            number: stored.number,
            name: stored.name.clone(),
            through: stored.through.clone(),
            joined_at: stored.joined_at,
        },
        key: stored.key.clone(),
        hub_key: stored.hub_key.clone(),
        revoked: stored.revoked,
    })
}

pub fn save(tx: &Write<'_>, joined: &Joined) -> Result<()> {
    let Membership {
        member,
        number,
        name,
        through,
        joined_at,
    } = &joined.membership;
    let stored = StoredMembership {
        member: member.clone(),
        number: *number,
        name: name.clone(),
        joined_at: *joined_at,
        key: joined.key.clone(),
        hub_key: joined.hub_key.clone(),
        through: through.clone(),
        revoked: joined.revoked,
        name_link: None,
        name_revision: 0,
        hub_restarting_since: None,
    };
    crate::others::forget(tx);
    tx.put(&MembershipWriter::new(), stored);
    Ok(())
}

pub fn welcomed(
    tx: &Write<'_>,
    member: &MemberId,
    number: MemberNumber,
    name: &str,
    link: LinkNumber,
) -> Result<()> {
    change(tx, member, |stored| {
        stored.number = number;
        stored.name = name.to_owned();
        stored.name_link = Some(link.0);
        stored.name_revision = 0;
        stored.hub_restarting_since = None;
        true
    })
}

pub fn hub_restarts(tx: &Write<'_>, since: UnixTime) -> Result<()> {
    let Some(joined) = load(&tx.state()) else {
        return Ok(());
    };
    change(tx, &joined.membership.member, |stored| {
        stored.hub_restarting_since = Some(since);
        true
    })
}

pub fn hub_restarting_since(state: &State) -> Option<UnixTime> {
    let stored = state.get::<MembershipKind>(&Key::new(MEMBERSHIP))?;
    stored.hub_restarting_since
}

pub fn named(
    tx: &Write<'_>,
    member: &MemberId,
    name: &str,
    link: LinkNumber,
    revision: u64,
) -> Result<()> {
    let revision = i64::try_from(revision)?;
    change(tx, member, |stored| {
        let newer = stored.name_link == Some(link.0) && stored.name_revision < revision;
        if newer {
            stored.name = name.to_owned();
            stored.name_revision = revision;
        }
        newer
    })
}

fn change(
    tx: &Write<'_>,
    member: &MemberId,
    changed: impl FnOnce(&mut StoredMembership) -> bool,
) -> Result<()> {
    let Some(mut stored) = stored(&tx.state(), member) else {
        return Ok(());
    };
    if changed(&mut stored) {
        tx.put(&MembershipWriter::new(), stored);
    }
    Ok(())
}

fn stored(state: &State, member: &MemberId) -> Option<StoredMembership> {
    let stored = state.get::<MembershipKind>(&Key::new(MEMBERSHIP))?;
    (&stored.member == member).then(|| stored.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkNumber(pub i64);

pub fn revoked(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    if stored(&tx.state(), member).is_some_and(|stored| !stored.revoked) {
        crate::notices::reservations::leave(tx);
        crate::others::forget(tx);
    }
    change(tx, member, |stored| {
        stored.revoked = true;
        true
    })
}

pub fn forget(tx: &Write<'_>) -> Result<()> {
    crate::notices::reservations::leave(tx);
    crate::others::forget(tx);
    tx.remove(&MembershipWriter::new(), &Key::new(MEMBERSHIP));
    Ok(())
}

#[cfg(test)]
mod tests;
