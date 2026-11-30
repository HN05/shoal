//! This machine's record of the hub it joined.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{Membership, PublicKey, Route};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::identity::KeyPair;

shoal_store::stored_record! {
    /// The command a membership reaches the hub through, `[machine.hub]
    /// connect`.
    ConnectCommand(Vec<String>) in hub_membership.connect;
    samples = vec![vec!["ssh".into(), "hub".into(), "shoal".into(), "hub".into(), "relay".into()]];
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
            "SELECT member_id, number, name, private_key, hub_key, url, connect, joined_at,
                    revoked
                FROM hub_membership WHERE id=1",
            [],
            |row| {
                Ok(Joined {
                    membership: Membership {
                        member: row.get("member_id")?,
                        number: row.get("number")?,
                        name: row.get("name")?,
                        through: through(row)?,
                        joined_at: row.get("joined_at")?,
                    },
                    key: KeyPair::from(row.get::<_, Vec<u8>>("private_key")?),
                    hub_key: row.get("hub_key")?,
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
    tx.execute(
        "INSERT OR REPLACE INTO hub_membership(
            id, member_id, number, name, private_key, hub_key, url, connect, joined_at, revoked
        ) VALUES (1,?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            member,
            number,
            name,
            joined.key.as_bytes(),
            joined.hub_key,
            url,
            connect,
            joined_at,
            joined.revoked
        ],
    )?;
    Ok(())
}

/// Record the `number` and `name` the hub welcomed the membership of
/// `member` with, which a later join may have replaced.
pub fn welcomed(tx: &Write<'_>, member: &MemberId, number: MemberNumber, name: &str) -> Result<()> {
    tx.execute(
        "UPDATE hub_membership SET number=?2, name=?3 WHERE id=1 AND member_id=?1",
        params![member, number, name],
    )?;
    Ok(())
}

/// Record the `name` the hub renamed the membership of `member` to, which
/// a later join may have replaced.
pub fn named(tx: &Write<'_>, member: &MemberId, name: &str) -> Result<()> {
    tx.execute(
        "UPDATE hub_membership SET name=?2 WHERE id=1 AND member_id=?1",
        params![member, name],
    )?;
    Ok(())
}

/// Record that the hub revoked the membership of `member`, which a later
/// join may have replaced.
pub fn revoked(tx: &Write<'_>, member: &MemberId) -> Result<()> {
    tx.execute(
        "UPDATE hub_membership SET revoked=1 WHERE id=1 AND member_id=?1",
        [member],
    )?;
    Ok(())
}

pub fn forget(tx: &Write<'_>) -> Result<()> {
    tx.execute("DELETE FROM hub_membership", [])?;
    Ok(())
}

#[cfg(test)]
mod tests;
