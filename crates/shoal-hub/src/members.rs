//! The hub's record of its members.
use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{
    Member, MemberKind, PublicKey, RevokedMember,
    availability::{AvailabilitySetting, Description},
};
use shoal_store::Write;

use shoal_core::refusal::{Reason, Refusal};
use shoal_protocol::time::UnixTime;

use crate::held_back;

/// A member as the store holds it.
#[derive(Debug)]
pub struct Recorded {
    pub member: Member,
    pub key: PublicKey,
    pub revoked_at: Option<UnixTime>,
}

const COLUMNS: &str =
    "id, number, kind, name, public_key, joined_at, version, last_seen, revoked_at";

fn recorded(row: &Row<'_>, own: &PublicKey) -> rusqlite::Result<Recorded> {
    let key: PublicKey = row.get("public_key")?;
    Ok(Recorded {
        member: Member {
            id: row.get("id")?,
            number: (row.get::<_, Option<MemberNumber>>("number")?).unwrap_or_default(),
            kind: row.get("kind")?,
            name: row.get("name")?,
            version: row.get("version")?,
            joined_at: row.get("joined_at")?,
            last_seen: row.get("last_seen")?,
            connected: false,
            hub: &key == own,
            availability: None,
            capacity: None,
            speeds: Default::default(),
            exclusive: None,
            unreported: None,
        },
        revoked_at: row.get("revoked_at")?,
        key,
    })
}

/// Record the hub's own machine, holding `own`, named `name`, unless it is.
/// A host name made only of digits takes a suffix, so it never reads as a
/// number.
pub fn record_own(tx: &Write<'_>, own: &PublicKey, name: &str) -> Result<()> {
    let recorded: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_members WHERE public_key=?1)",
        [own],
        |row| row.get(0),
    )?;
    if !recorded {
        let name = match MemberNumber::selects(name) {
            true => format!("{name}-1"),
            false => name.to_owned(),
        };
        join(tx, MemberKind::Machine, &name, own)?;
    }
    Ok(())
}

/// Record a new member of `kind` named `name`, which proves `key`, under a
/// new ID and the smallest number free.
pub fn join(tx: &Write<'_>, kind: MemberKind, name: &str, key: &PublicKey) -> Result<MemberId> {
    let taken: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_members WHERE public_key=?1)",
        [key],
        |row| row.get(0),
    )?;
    if taken {
        bail!("this key is paired already; a joining machine or device makes a key of its own");
    }
    let id = MemberId::generate();
    let now = UnixTime::now();
    let number = free_number(tx, now)?;
    tx.execute(
        "INSERT INTO hub_members(id, number, kind, name, public_key, joined_at)
            VALUES (?1,?2,?3,?4,?5,?6)",
        params![id, number, kind, name, key, now],
    )?;
    Ok(id)
}

/// The smallest number no member holds, once each revoked member whose
/// quiet period ended by `now` gave its number up.
fn free_number(tx: &Write<'_>, now: UnixTime) -> Result<MemberNumber> {
    release_quiet_numbers(tx, now)?;
    Ok(tx.query_row(
        "WITH held(number) AS (SELECT number FROM hub_members WHERE number IS NOT NULL)
        SELECT MIN(n) FROM (SELECT 1 AS n UNION ALL SELECT number+1 FROM held)
            WHERE n NOT IN (SELECT number FROM held)",
        [],
        |row| row.get(0),
    )?)
}

/// Have each revoked member whose number's quiet period ended by `now`
/// give the number up.
fn release_quiet_numbers(tx: &Write<'_>, now: UnixTime) -> Result<()> {
    tx.execute(
        "UPDATE hub_members SET number=NULL WHERE revoked_at < ?1",
        [held_back::quiet_since(now)],
    )?;
    Ok(())
}

/// The member `id`, revoked or not.
pub fn find(tx: &Connection, id: &MemberId, own: &PublicKey) -> Result<Option<Recorded>> {
    let query = format!("SELECT {COLUMNS} FROM hub_members WHERE id=?1");
    Ok(tx
        .query_row(&query, [id], |row| recorded(row, own))
        .optional()?)
}

/// The name of the member `id`, revoked or not.
pub fn name(tx: &Connection, id: &MemberId) -> Result<Option<String>> {
    Ok(tx
        .query_row("SELECT name FROM hub_members WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
}

/// Every member the hub has not revoked, its own machine first.
pub fn list(tx: &Connection, own: &PublicKey) -> Result<Vec<Member>> {
    let recorded = members(tx, own, "revoked_at IS NULL", [own])?;
    Ok(recorded
        .into_iter()
        .map(|recorded| recorded.member)
        .collect())
}

/// The members the hub revoked whose numbers wait out their quiet period
/// as of `now`, by number.
pub fn revoked(tx: &Connection, own: &PublicKey, now: UnixTime) -> Result<Vec<RevokedMember>> {
    let since = held_back::quiet_since(now);
    let condition = "revoked_at >= ?2 AND number IS NOT NULL";
    let recorded = members(tx, own, condition, params![own, since])?;
    Ok((recorded.into_iter())
        .filter_map(|recorded| {
            let revoked_at = recorded.revoked_at?;
            Some(RevokedMember {
                member: recorded.member,
                revoked_at,
            })
        })
        .collect())
}

/// The members `condition` picks, its own machine first, then by number.
/// `params` bind the hub's key `own` as `?1`, then the condition's own.
fn members(
    tx: &Connection,
    own: &PublicKey,
    condition: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Recorded>> {
    let query = format!(
        "SELECT {COLUMNS} FROM hub_members WHERE {condition}
            ORDER BY public_key=?1 DESC, number, joined_at, id"
    );
    let mut statement = tx.prepare(&query)?;
    let members = statement.query_map(params, |row| recorded(row, own))?;
    Ok(members.collect::<rusqlite::Result<_>>()?)
}

/// The member that `selector`, its number, its ID or a name only one
/// member has, names among those the hub has not revoked.
pub fn select(tx: &Connection, selector: &str, own: &PublicKey) -> Result<Member> {
    let members = list(tx, own)?;
    if MemberNumber::selects(selector) {
        let number = selector.parse::<MemberNumber>().ok();
        return (members.into_iter())
            .find(|member| Some(member.number) == number)
            .ok_or_else(|| unknown(selector));
    }
    if let Some(member) = members.iter().find(|member| member.id.as_str() == selector) {
        return Ok(member.clone());
    }
    let mut named = members.into_iter().filter(|member| member.name == selector);
    match (named.next(), named.next()) {
        (Some(member), None) => Ok(member),
        (Some(_), Some(_)) => Err(Refusal::new(
            Reason::NotFound,
            format!(
                "several members are named {selector}; name one by the number shoal hub ls shows"
            ),
        )
        .into()),
        (None, _) => Err(unknown(selector)),
    }
}

fn unknown(selector: &str) -> anyhow::Error {
    Refusal::new(
        Reason::NotFound,
        format!("no machine or device of the hub is {selector}; shoal hub ls lists them"),
    )
    .into()
}

/// Revoke `id`'s credential, which its links then cannot open.
pub fn revoke(tx: &Write<'_>, id: &MemberId) -> Result<()> {
    tx.execute(
        "UPDATE hub_members SET revoked_at=?2 WHERE id=?1 AND revoked_at IS NULL",
        params![id, UnixTime::now()],
    )?;
    Ok(())
}

/// Name `id` `name`.
pub fn rename(tx: &Write<'_>, id: &MemberId, name: &str) -> Result<()> {
    tx.execute(
        "UPDATE hub_members SET name=?2 WHERE id=?1",
        params![id, name],
    )?;
    Ok(())
}

/// Whether a member other than `except` that the hub has not revoked is
/// named `name`.
pub fn name_held(tx: &Connection, name: &str, except: &MemberId) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_members
            WHERE name=?1 AND id<>?2 AND revoked_at IS NULL)",
        params![name, except],
        |row| row.get(0),
    )?)
}

/// Whether `text` is the ID of a member, revoked or not.
pub fn is_id(tx: &Connection, text: &str) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_members WHERE id=?1)",
        [text],
        |row| row.get(0),
    )?)
}

/// Record that `id` connected now, or its link ended now, with `version`.
pub fn seen(tx: &Write<'_>, id: &MemberId, version: &str) -> Result<()> {
    tx.execute(
        "UPDATE hub_members SET last_seen=?2, version=?3 WHERE id=?1",
        params![id, UnixTime::now(), version],
    )?;
    Ok(())
}

/// Whether `id` names a member the hub has not revoked.
pub fn admitted(tx: &Connection, id: &MemberId) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_members WHERE id=?1 AND revoked_at IS NULL)",
        [id],
        |row| row.get(0),
    )?)
}

pub fn describe(tx: &Write<'_>, id: &MemberId, description: Description) -> Result<()> {
    let takeover_after = description.takeover_after_minutes.minutes();
    tx.execute(
        "UPDATE hub_members SET battery=?2, availability=?3, takeover_after_minutes=?4
         WHERE id=?1",
        params![
            id,
            description.battery,
            description.availability,
            takeover_after
        ],
    )?;
    Ok(())
}

/// What the machine `id` last said of itself: whether it has a battery,
/// none before it said, and its setting.
pub fn description(tx: &Connection, id: &MemberId) -> Result<(Option<bool>, AvailabilitySetting)> {
    Ok(tx.query_row(
        "SELECT battery, availability FROM hub_members WHERE id=?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

#[cfg(test)]
mod tests;
