//! This machine's record of the hub it joined.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{HubUrl, Membership, PublicKey, Route};
use shoal_store::{Key, State, Write};

use crate::identity::KeyPair;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// This machine's membership of a hub: the route it joined through,
    /// whether the hub revoked it, and the rest it keeps.
    pub(crate) MembershipKind(StoredMembership) kind hub_membership {
        fn key(_: &StoredMembership) -> Key {
            Key::new(MEMBERSHIP)
        }
    }
    schema = crate::SCHEMA;
    writer = MembershipWriter;
    samples = tests::memberships();
}

/// The key of the one record of [`MembershipKind`].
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
    /// The URL it reaches the hub at, for a membership that joined through
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<HubUrl>,
    /// The command it reaches the hub through, `[machine.hub] connect`, for
    /// a membership that joined through one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connect: Option<Vec<String>>,
    /// The hub revoked it, so this machine no longer connects.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    revoked: bool,
    /// The link whose welcome gave it its name, which renames on other
    /// links leave alone; none before a welcome.
    name_link: Option<i64>,
    /// The revision of the latest rename on that link.
    #[serde(default)]
    name_revision: i64,
}

impl StoredMembership {
    /// The route it joined through, its URL or command.
    fn through(&self) -> Option<Route> {
        match (&self.url, &self.connect) {
            (_, Some(command)) => Some(Route::Command(command.clone())),
            (Some(url), None) => Some(Route::Url(url.clone())),
            (None, None) => None,
        }
    }
}

/// The membership as the store holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    pub membership: Membership,
    pub key: KeyPair,
    pub hub_key: PublicKey,
    /// The hub revoked it, so this machine no longer connects.
    pub revoked: bool,
}

pub fn load(state: &State) -> Option<Joined> {
    let stored = state.get::<MembershipKind>(&Key::new(MEMBERSHIP))?;
    Some(Joined {
        membership: Membership {
            member: stored.member.clone(),
            number: stored.number,
            name: stored.name.clone(),
            through: stored.through()?,
            joined_at: stored.joined_at,
        },
        key: stored.key.clone(),
        hub_key: stored.hub_key.clone(),
        revoked: stored.revoked,
    })
}

/// Keep `joined` as this machine's membership, replacing any other.
pub fn save(tx: &Write<'_>, joined: &Joined) -> Result<()> {
    let Membership {
        member,
        number,
        name,
        through,
        joined_at,
    } = &joined.membership;
    let (url, connect) = match through {
        Route::Url(url) => (Some(url.clone()), None),
        Route::Command(command) => (None, Some(command.clone())),
    };
    let stored = StoredMembership {
        member: member.clone(),
        number: *number,
        name: name.clone(),
        joined_at: *joined_at,
        key: joined.key.clone(),
        hub_key: joined.hub_key.clone(),
        url,
        connect,
        revoked: joined.revoked,
        name_link: None,
        name_revision: 0,
    };
    tx.put(&MembershipWriter::new(), stored);
    Ok(())
}

/// Record the `number` and `name` the hub welcomed the membership of
/// `member` with on the link `link`, which a later join may have replaced.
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
        true
    })
}

/// Record the `name` the hub renamed the membership of `member` to, in a
/// call of `revision` on the link `link`, unless a later join, a later
/// link's welcome or a newer name on the same link replaced it.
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

/// Apply `changed` to the membership of `member`, unless a later join
/// replaced it, and keep the result when `changed` says it changed it.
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

/// The stored membership of `member`, none when this machine's membership
/// is another's.
fn stored(state: &State, member: &MemberId) -> Option<StoredMembership> {
    let stored = state.get::<MembershipKind>(&Key::new(MEMBERSHIP))?;
    (&stored.member == member).then(|| stored.clone())
}

/// Which link of its daemon run brought this machine a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkNumber(pub i64);

/// Record that the hub revoked the membership of `member`, which a later
/// join may have replaced.
pub fn revoked(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    change(tx, member, |stored| {
        stored.revoked = true;
        true
    })
}

pub fn forget(tx: &Write<'_>) -> Result<()> {
    tx.remove(&MembershipWriter::new(), &Key::new(MEMBERSHIP));
    Ok(())
}

#[cfg(test)]
mod tests;
