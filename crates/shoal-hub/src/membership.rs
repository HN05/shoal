//! This machine's record of the hub it joined.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{Membership, PublicKey, Route};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::identity::KeyPair;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// The command a membership reaches the hub through, `[machine.hub]
    /// connect`.
    ConnectCommand(Vec<String>) in hub_membership.connect;
    schema = crate::SCHEMA;
    samples = vec![vec!["ssh".into(), "hub".into(), "shoal".into(), "hub".into(), "relay".into()]];
}

shoal_store::stored_record! {
    /// What this machine keeps of its membership beside the route it joined
    /// through and whether the hub revoked it.
    MembershipRecord(StoredMembership) in hub_membership.record;
    schema = crate::SCHEMA;
    samples = tests::memberships();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredMembership {
    member: MemberId,
    number: MemberNumber,
    name: String,
    joined_at: UnixTime,
    #[schemars(with = "String")]
    key: KeyPair,
    hub_key: PublicKey,
    /// The link whose welcome gave it its name, which renames on other
    /// links leave alone; none before a welcome.
    name_link: Option<i64>,
    /// The revision of the latest rename on that link.
    #[serde(default)]
    name_revision: i64,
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

pub fn load(tx: &Connection) -> Result<Option<Joined>> {
    Ok(tx
        .query_row(
            "SELECT url, connect, revoked, record FROM hub_membership WHERE id=1",
            [],
            |row| {
                let stored = row.get::<_, Json<MembershipRecord>>("record")?.into_inner();
                Ok(Joined {
                    membership: Membership {
                        member: stored.member,
                        number: stored.number,
                        name: stored.name,
                        through: through(row)?,
                        joined_at: stored.joined_at,
                    },
                    key: stored.key,
                    hub_key: stored.hub_key,
                    revoked: row.get("revoked")?,
                })
            },
        )
        .optional()?)
}

/// The route a membership's `row` joined through, its URL or command.
fn through(row: &rusqlite::Row<'_>) -> rusqlite::Result<Route> {
    let connect: Option<Json<ConnectCommand>> = row.get("connect")?;
    match connect {
        Some(command) => Ok(Route::Command(command.into_inner())),
        None => row.get("url").map(Route::Url),
    }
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
        Route::Url(url) => (Some(url), None),
        Route::Command(command) => (None, Some(Json::<ConnectCommand>::new(command.clone()))),
    };
    let stored = StoredMembership {
        member: member.clone(),
        number: *number,
        name: name.clone(),
        joined_at: *joined_at,
        key: joined.key.clone(),
        hub_key: joined.hub_key.clone(),
        name_link: None,
        name_revision: 0,
    };
    tx.execute(
        "INSERT OR REPLACE INTO hub_membership(id, url, connect, revoked, record)
            VALUES (1,?1,?2,?3,?4)",
        params![
            url,
            connect,
            joined.revoked,
            Json::<MembershipRecord>::new(stored)
        ],
    )?;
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
    let Some(mut stored) = stored(tx, member)? else {
        return Ok(());
    };
    if changed(&mut stored) {
        write(tx, stored)?;
    }
    Ok(())
}

/// Keep `stored` as this machine's membership.
fn write(tx: &Write<'_>, stored: StoredMembership) -> Result<()> {
    tx.execute(
        "UPDATE hub_membership SET record=?1 WHERE id=1",
        [Json::<MembershipRecord>::new(stored)],
    )?;
    Ok(())
}

/// The stored membership of `member`, none when this machine's membership
/// is another's.
fn stored(tx: &Connection, member: &MemberId) -> Result<Option<StoredMembership>> {
    let stored: Option<Json<MembershipRecord>> = tx
        .query_row("SELECT record FROM hub_membership WHERE id=1", [], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(stored
        .map(Json::into_inner)
        .filter(|stored| &stored.member == member))
}

/// Which link of its daemon run brought this machine a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkNumber(pub i64);

/// Record that the hub revoked the membership of `member`, which a later
/// join may have replaced.
pub fn revoked(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    if stored(tx, member)?.is_some() {
        mark_revoked(tx)?;
    }
    Ok(())
}

/// Record that the hub revoked this machine's membership.
fn mark_revoked(tx: &Write<'_>) -> Result<()> {
    tx.execute("UPDATE hub_membership SET revoked=1 WHERE id=1", [])?;
    Ok(())
}

pub fn forget(tx: &Write<'_>) -> Result<()> {
    tx.execute("DELETE FROM hub_membership", [])?;
    Ok(())
}

#[cfg(test)]
mod tests;
