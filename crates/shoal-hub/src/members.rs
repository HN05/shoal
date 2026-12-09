//! The hub's record of its members.
use anyhow::{Result, bail};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{
    Member, MemberKind, PublicKey, RevokedMember,
    availability::{AvailabilitySetting, Description},
};
use shoal_selectors::Kind;
use shoal_store::{State, Write};

use shoal_core::refusal::{Reason, Refusal};
use shoal_protocol::time::UnixTime;

use crate::held_back;
use record::{HubMember, StoredMember};

/// A member as the store holds it.
#[derive(Debug)]
pub struct Recorded {
    pub member: Member,
    pub key: PublicKey,
    pub revoked_at: Option<UnixTime>,
}

fn recorded(member: &HubMember, own: &PublicKey) -> Recorded {
    let HubMember {
        id,
        number,
        kind,
        key,
        stored,
        ..
    } = member.clone();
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
            restarting_until: (stored.restart).and_then(|restart| restart.window_ends()),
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
    if !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()) {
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
    if !record::holds(&tx.state(), own) {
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
    if record::holds(&tx.state(), key) {
        bail!("this key is paired already; a joining machine or device makes a key of its own");
    }
    let id = MemberId::generate();
    let now = UnixTime::now();
    let number = free_number(tx, now);
    record::insert(
        tx,
        (&id, Some(number)),
        kind,
        key,
        StoredMember::new(name, now),
    );
    Ok(id)
}

/// The smallest number no member holds, once each revoked member whose
/// quiet period ended by `now` gave its number up.
fn free_number(tx: &Write<'_>, now: UnixTime) -> MemberNumber {
    release_quiet_numbers(tx, now);
    record::smallest_free_number(&tx.state())
}

/// Have each revoked member whose number's quiet period ended by `now`
/// give the number up.
fn release_quiet_numbers(tx: &Write<'_>, now: UnixTime) {
    let state = tx.state();
    let members: Vec<&HubMember> = record::all(&state).collect();
    for id in quiet_numbers(&members, held_back::quiet_since(now)) {
        record::release_number(tx, id);
    }
}

/// The members of `rows` that hold a number the hub revoked them before
/// `quiet_since`, which ends their quiet period.
fn quiet_numbers<'a>(rows: &[&'a HubMember], quiet_since: UnixTime) -> Vec<&'a MemberId> {
    (rows.iter())
        .filter(|row| row.number.is_some())
        .filter(|row| (row.stored.revoked_at).is_some_and(|revoked| revoked < quiet_since))
        .map(|row| &row.id)
        .collect()
}

/// The member `id`, revoked or not.
pub fn find(state: &State, id: &MemberId, own: &PublicKey) -> Option<Recorded> {
    record::get(state, id).map(|member| recorded(member, own))
}

/// The name of the member `id`, revoked or not.
pub fn name(state: &State, id: &MemberId) -> Option<String> {
    record::stored(state, id).map(|stored| stored.name.clone())
}

/// Every member the hub has not revoked, its own machine first.
pub fn list(state: &State, own: &PublicKey) -> Vec<Member> {
    let recorded = members(state, own, |recorded| recorded.revoked_at.is_none());
    recorded
        .into_iter()
        .map(|recorded| recorded.member)
        .collect()
}

/// The members the hub revoked whose numbers wait out their quiet period
/// as of `now`, by number.
pub fn revoked(state: &State, own: &PublicKey, now: UnixTime) -> Vec<RevokedMember> {
    let since = held_back::quiet_since(now);
    let quiet = |recorded: &Recorded| {
        let numbered = recorded.member.number != MemberNumber::default();
        numbered && recorded.revoked_at.is_some_and(|revoked| revoked >= since)
    };
    let recorded = members(state, own, quiet);
    (recorded.into_iter())
        .filter_map(|recorded| {
            let revoked_at = recorded.revoked_at?;
            Some(RevokedMember {
                member: recorded.member,
                revoked_at,
            })
        })
        .collect()
}

/// The members `picked` picks, the hub's own machine, which holds `own`,
/// first, then by number.
fn members(state: &State, own: &PublicKey, picked: impl Fn(&Recorded) -> bool) -> Vec<Recorded> {
    in_order(record::all(state), own, picked)
}

/// The members of `rows` that `picked` picks, the hub's own machine first,
/// then by number, join time and ID.
fn in_order<'a>(
    rows: impl IntoIterator<Item = &'a HubMember>,
    own: &PublicKey,
    picked: impl Fn(&Recorded) -> bool,
) -> Vec<Recorded> {
    let mut members: Vec<_> = (rows.into_iter())
        .map(|member| recorded(member, own))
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
pub fn select(state: &State, selector: &str, own: &PublicKey) -> Result<Member> {
    let members = list(state, own);
    if let Some(member) = members.iter().find(|member| member.id.as_str() == selector) {
        return Ok(member.clone());
    }
    if let Some(digits) = Kind::Machine.digits(selector) {
        let number = digits.parse::<MemberNumber>().ok();
        return (members.into_iter())
            .find(|member| Some(member.number) == number)
            .ok_or_else(|| unknown(selector));
    }
    let mut named = members.into_iter().filter(|member| member.name == selector);
    match (named.next(), named.next()) {
        (Some(member), None) => Ok(member),
        (Some(_), Some(_)) => Err(Refusal::new(
            Reason::NotFound,
            format!(
                "several members are named {selector}; name one by the number shoal network ls shows"
            ),
        )
        .into()),
        (None, _) => Err(unknown(selector)),
    }
}

fn unknown(selector: &str) -> anyhow::Error {
    Refusal::new(
        Reason::NotFound,
        format!("no machine or device of the network is {selector}; shoal network ls lists them"),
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
pub fn name_held(state: &State, name: &str, except: &MemberId) -> bool {
    holds_name(record::all(state), name, except)
}

/// Whether a member of `rows` but `except` that the hub has not revoked is
/// named `name`.
fn holds_name<'a>(
    rows: impl IntoIterator<Item = &'a HubMember>,
    name: &str,
    except: &MemberId,
) -> bool {
    (rows.into_iter())
        .any(|row| &row.id != except && row.stored.name == name && row.stored.revoked_at.is_none())
}

/// Whether `text` is the ID of a member, revoked or not.
pub fn is_id(state: &State, text: &str) -> bool {
    record::get(state, &MemberId::from(text.to_owned())).is_some()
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

/// Record that `id` runs `version`, as a refusal of its link whose
/// challenge it signed says. The hub saw no link of it, so when it last
/// did stays.
pub fn runs(tx: &Write<'_>, id: &MemberId, version: &str) -> Result<()> {
    let version = version.to_owned();
    record::update(tx, id, |stored| stored.version = Some(version))?;
    Ok(())
}

/// Whether `id` names a member the hub has not revoked.
pub fn admitted(state: &State, id: &MemberId) -> bool {
    let stored = record::stored(state, id);
    stored.is_some_and(|stored| stored.revoked_at.is_none())
}

pub fn describe(tx: &Write<'_>, id: &MemberId, description: Description) -> Result<()> {
    record::describe(tx, id, description.battery, description.availability);
    let takeover_after = description.takeover_after_minutes.minutes();
    record::update(tx, id, |stored| {
        stored.takeover_after_minutes = Some(takeover_after);
    })?;
    Ok(())
}

/// What the machine `id` last said of itself: whether it has a battery,
/// none before it said, and its setting; none for no member.
pub fn description(state: &State, id: &MemberId) -> Option<(Option<bool>, AvailabilitySetting)> {
    record::get(state, id).map(|member| (member.battery, member.availability))
}

pub(crate) mod links;
pub(crate) mod record;
#[cfg(test)]
mod tests;
