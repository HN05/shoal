//! The hub's row of each member: the columns SQL keys or checks, and the
//! record of the rest, which the hub's modules read and change through
//! this one.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::{MemberId, MemberNumber};
use shoal_protocol::hub::{MemberKind, PublicKey, availability::AvailabilitySetting};
use shoal_store::Write;
use shoal_store::records::Json;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What the hub keeps of a member beside its ID, number, kind, key and
    /// what it said of its battery and availability.
    pub(crate) MemberRecord(StoredMember) in hub_members.record;
    schema = crate::SCHEMA;
    samples = tests::members();
}

/// What the hub keeps of a member in its record.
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
            link: None,
            leaving: false,
        }
    }
}

/// A member's row.
pub(crate) struct MemberRow {
    pub id: MemberId,
    /// None once a member the hub revoked gave its number up.
    pub number: Option<MemberNumber>,
    pub kind: MemberKind,
    pub key: PublicKey,
    pub stored: StoredMember,
}

const COLUMNS: &str = "id, number, kind, public_key, record";

fn member_row(row: &Row<'_>) -> rusqlite::Result<MemberRow> {
    Ok(MemberRow {
        id: row.get("id")?,
        number: row.get("number")?,
        kind: row.get("kind")?,
        key: row.get("public_key")?,
        stored: row.get::<_, Json<MemberRecord>>("record")?.into_inner(),
    })
}

/// Record the member `id` of `kind`, which proves `key`, under `number`.
pub(crate) fn insert(
    tx: &Write<'_>,
    (id, number): (&MemberId, MemberNumber),
    kind: MemberKind,
    key: &PublicKey,
    stored: StoredMember,
) -> Result<()> {
    tx.execute(
        "INSERT INTO hub_members(id, number, kind, public_key, record) VALUES (?1,?2,?3,?4,?5)",
        params![id, number, kind, key, Json::<MemberRecord>::new(stored)],
    )?;
    Ok(())
}

/// The row of the member `id`, revoked or not.
pub(crate) fn row(tx: &Connection, id: &MemberId) -> Result<Option<MemberRow>> {
    let query = format!("SELECT {COLUMNS} FROM hub_members WHERE id=?1");
    Ok(tx.query_row(&query, [id], member_row).optional()?)
}

/// The row of every member, revoked or not.
pub(crate) fn rows(tx: &Connection) -> Result<Vec<MemberRow>> {
    let mut statement = tx.prepare_cached(&format!("SELECT {COLUMNS} FROM hub_members"))?;
    let rows = statement.query_map([], member_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What the hub keeps of the member `id`, none for no member.
pub(crate) fn stored(tx: &Connection, id: &MemberId) -> Result<Option<StoredMember>> {
    let stored: Option<Json<MemberRecord>> = tx
        .query_row("SELECT record FROM hub_members WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(stored.map(Json::into_inner))
}

/// Change what the hub keeps of the member `id` as `change` does,
/// returning whether that changed it: never for no member.
pub(crate) fn update(
    tx: &Write<'_>,
    id: &MemberId,
    change: impl FnOnce(&mut StoredMember),
) -> Result<bool> {
    let Some(before) = stored(tx, id)? else {
        return Ok(false);
    };
    let mut after = before.clone();
    change(&mut after);
    if after == before {
        return Ok(false);
    }
    write(tx, id, after)?;
    Ok(true)
}

/// Keep `stored` as what the hub keeps of the member `id`.
fn write(tx: &Write<'_>, id: &MemberId, stored: StoredMember) -> Result<()> {
    tx.execute(
        "UPDATE hub_members SET record=?2 WHERE id=?1",
        params![id, Json::<MemberRecord>::new(stored)],
    )?;
    Ok(())
}

/// Record what the machine `id` said of its battery and availability.
pub(crate) fn describe(
    tx: &Write<'_>,
    id: &MemberId,
    battery: bool,
    availability: AvailabilitySetting,
) -> Result<()> {
    tx.execute(
        "UPDATE hub_members SET battery=?2, availability=?3 WHERE id=?1",
        params![id, battery, availability],
    )?;
    Ok(())
}

/// The smallest number no member holds.
pub(crate) fn smallest_free_number(tx: &Connection) -> Result<MemberNumber> {
    Ok(tx.query_row(
        "WITH held(number) AS (SELECT number FROM hub_members WHERE number IS NOT NULL)
        SELECT MIN(n) FROM (SELECT 1 AS n UNION ALL SELECT number+1 FROM held)
            WHERE n NOT IN (SELECT number FROM held)",
        [],
        |row| row.get(0),
    )?)
}

/// Have the member `id` give its number up.
pub(crate) fn release_number(tx: &Write<'_>, id: &MemberId) -> Result<()> {
    tx.execute("UPDATE hub_members SET number=NULL WHERE id=?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests;
