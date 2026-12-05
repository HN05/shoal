//! The hub's record of its members.
use anyhow::{Result, bail};
use rusqlite::Connection;
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{
    Member, MemberKind, PublicKey, RevokedMember,
    availability::{AvailabilitySetting, Description},
};
use shoal_store::Write;

use shoal_core::refusal::{Reason, Refusal};
use shoal_protocol::time::UnixTime;

use crate::held_back;
use record::{MemberRow, StoredMember};

/// A member as the store holds it.
#[derive(Debug)]
pub struct Recorded {
    pub member: Member,
    pub key: PublicKey,
    pub revoked_at: Option<UnixTime>,
}

fn recorded(row: MemberRow, own: &PublicKey) -> Recorded {
    let MemberRow {
        id,
        number,
        kind,
        key,
        stored,
    } = row;
    Recorded {
        member: Member {
            id,
            number: number.unwrap_or_default(),
            kind,
            name: stored.name,
            version: stored.version,
            joined_at: stored.joined_at,
            last_seen: stored.last_seen,
            connected: false,
            hub: &key == own,
            availability: None,
            capacity: None,
            speeds: Default::default(),
            exclusive: None,
            unreported: None,
        },
        revoked_at: stored.revoked_at,
        key,
    }
}

/// Why `name` cannot name a member: it reads as a member's number, or as a
/// selector, which no machine's name may.
pub fn unselectable_name(name: &str) -> Option<&'static str> {
    if MemberNumber::selects(name) {
        Some("a name made only of digits would read as a member's number")
    } else if shoal_protocol::validate::selector_shaped(name) {
        Some("a name of lowercase letters followed by digits would read as a selector")
    } else {
        None
    }
}

/// Record the hub's own machine, holding `own`, named `name`, unless it is.
/// A host name that [`unselectable_name`] refuses takes a suffix, so it
/// reads as a name.
pub fn record_own(tx: &Write<'_>, own: &PublicKey, name: &str) -> Result<()> {
    if !holds(tx, own)? {
        let name = match unselectable_name(name) {
            Some(_) => format!("{name}-1"),
            None => name.to_owned(),
        };
        join(tx, MemberKind::Machine, &name, own)?;
    }
    Ok(())
}

/// Record a new member of `kind` named `name`, which proves `key`, under a
/// new ID and the smallest number free.
pub fn join(tx: &Write<'_>, kind: MemberKind, name: &str, key: &PublicKey) -> Result<MemberId> {
    if holds(tx, key)? {
        bail!("this key is paired already; a joining machine or device makes a key of its own");
    }
    let id = MemberId::generate();
    let now = UnixTime::now();
    let number = free_number(tx, now)?;
    record::insert(tx, (&id, number), kind, key, StoredMember::new(name, now))?;
    Ok(id)
}

/// Whether a member proves `key`.
fn holds(tx: &Connection, key: &PublicKey) -> Result<bool> {
    shoal_store::exists(tx, "SELECT 1 FROM hub_members WHERE public_key=?1", [key])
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
    let rows = record::rows(tx)?;
    for id in quiet_numbers(&rows, held_back::quiet_since(now)) {
        record::release_number(tx, id)?;
    }
    Ok(())
}

/// The members of `rows` that hold a number the hub revoked them before
/// `quiet_since`, which ends their quiet period.
fn quiet_numbers(rows: &[MemberRow], quiet_since: UnixTime) -> Vec<&MemberId> {
    (rows.iter())
        .filter(|row| row.number.is_some())
        .filter(|row| (row.stored.revoked_at).is_some_and(|revoked| revoked < quiet_since))
        .map(|row| &row.id)
        .collect()
}

/// The member `id`, revoked or not.
pub fn find(tx: &Connection, id: &MemberId, own: &PublicKey) -> Result<Option<Recorded>> {
    let row = record::row(tx, id)?;
    Ok(row.map(|row| recorded(row, own)))
}

/// The name of the member `id`, revoked or not.
pub fn name(tx: &Connection, id: &MemberId) -> Result<Option<String>> {
    Ok(record::stored(tx, id)?.map(|stored| stored.name))
}

/// Every member the hub has not revoked, its own machine first.
pub fn list(tx: &Connection, own: &PublicKey) -> Result<Vec<Member>> {
    let recorded = members(tx, own, |recorded| recorded.revoked_at.is_none())?;
    Ok(recorded
        .into_iter()
        .map(|recorded| recorded.member)
        .collect())
}

/// The members the hub revoked whose numbers wait out their quiet period
/// as of `now`, by number.
pub fn revoked(tx: &Connection, own: &PublicKey, now: UnixTime) -> Result<Vec<RevokedMember>> {
    let since = held_back::quiet_since(now);
    let quiet = |recorded: &Recorded| {
        let numbered = recorded.member.number != MemberNumber::default();
        numbered && recorded.revoked_at.is_some_and(|revoked| revoked >= since)
    };
    let recorded = members(tx, own, quiet)?;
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

/// The members `picked` picks, the hub's own machine, which holds `own`,
/// first, then by number.
fn members(
    tx: &Connection,
    own: &PublicKey,
    picked: impl Fn(&Recorded) -> bool,
) -> Result<Vec<Recorded>> {
    Ok(in_order(record::rows(tx)?, own, picked))
}

/// The members of `rows` that `picked` picks, the hub's own machine first,
/// then by number, join time and ID.
fn in_order(
    rows: Vec<MemberRow>,
    own: &PublicKey,
    picked: impl Fn(&Recorded) -> bool,
) -> Vec<Recorded> {
    let mut members: Vec<_> = (rows.into_iter())
        .map(|row| recorded(row, own))
        .filter(|recorded| picked(recorded))
        .collect();
    members.sort_by(|a, b| {
        let order = |recorded: &Recorded| {
            let member = &recorded.member;
            (
                !member.hub,
                member.number,
                member.joined_at,
                member.id.clone(),
            )
        };
        order(a).cmp(&order(b))
    });
    members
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
    let now = UnixTime::now();
    record::update(tx, id, |stored| {
        stored.revoked_at.get_or_insert(now);
    })?;
    Ok(())
}

/// Name `id` `name`.
pub fn rename(tx: &Write<'_>, id: &MemberId, name: &str) -> Result<()> {
    record::update(tx, id, |stored| stored.name = name.to_owned())?;
    Ok(())
}

/// Whether a member other than `except` that the hub has not revoked is
/// named `name`.
pub fn name_held(tx: &Connection, name: &str, except: &MemberId) -> Result<bool> {
    Ok(holds_name(&record::rows(tx)?, name, except))
}

/// Whether a member of `rows` but `except` that the hub has not revoked is
/// named `name`.
fn holds_name(rows: &[MemberRow], name: &str, except: &MemberId) -> bool {
    (rows.iter())
        .any(|row| &row.id != except && row.stored.name == name && row.stored.revoked_at.is_none())
}

/// Whether `text` is the ID of a member, revoked or not.
pub fn is_id(tx: &Connection, text: &str) -> Result<bool> {
    shoal_store::exists(tx, "SELECT 1 FROM hub_members WHERE id=?1", [text])
}

/// Record that `id` connected now, or its link ended now, with `version`.
pub fn seen(tx: &Write<'_>, id: &MemberId, version: &str) -> Result<()> {
    let now = UnixTime::now();
    record::update(tx, id, |stored| {
        stored.last_seen = Some(now);
        stored.version = Some(version.to_owned());
    })?;
    Ok(())
}

/// Whether `id` names a member the hub has not revoked.
pub fn admitted(tx: &Connection, id: &MemberId) -> Result<bool> {
    let stored = record::stored(tx, id)?;
    Ok(stored.is_some_and(|stored| stored.revoked_at.is_none()))
}

pub fn describe(tx: &Write<'_>, id: &MemberId, description: Description) -> Result<()> {
    record::describe(tx, id, description.battery, description.availability)?;
    let takeover_after = description.takeover_after_minutes.minutes();
    record::update(tx, id, |stored| {
        stored.takeover_after_minutes = Some(takeover_after);
    })?;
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

pub(crate) mod links;
pub(crate) mod record;
#[cfg(test)]
mod tests;
