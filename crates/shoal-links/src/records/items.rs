//! The rows of a space's recorded items: core's `space_items` holds each
//! item's relation and kind for the other subsystems, and the links'
//! `space_item_details` the rest, keyed on that row.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::{link::LinkKind, reference::ItemRef};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::Relation, time::UnixTime};
use shoal_store::Write;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// A recorded item's details, beside its space, its relation and its
    /// URL.
    ItemRecord(Details) in space_item_details.record;
    schema = crate::SCHEMA;
    samples = tests::details();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct Details {
    title: Option<String>,
    /// When the space recorded it, which orders the space's items.
    created_at: UnixTime,
}

/// An item the space records, with its relation.
pub struct Recorded {
    pub relation: Relation,
    pub kind: LinkKind,
    pub url: ItemRef,
    pub title: Option<String>,
}

/// The space `id`'s recorded items, in the order it recorded them.
pub fn of_space(db: &Connection, id: &SpaceId) -> rusqlite::Result<Vec<Recorded>> {
    let rows = db
        .prepare_cached(
            "SELECT i.relation,i.kind,i.url,i.rowid,d.record FROM space_items i
             JOIN space_item_details d USING(space_id,relation,url)
             WHERE i.space_id=?1",
        )?
        .query_map([id], |row| {
            let details = row.get::<_, Json<ItemRecord>>(4)?.into_inner();
            let kind = row.get(1)?;
            let item = Recorded {
                relation: row.get(0)?,
                kind,
                url: item_url(kind, &row.get::<_, String>(2)?)?,
                title: details.title,
            };
            Ok(((details.created_at, row.get::<_, i64>(3)?), item))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(in_order(rows))
}

/// The relations `items` record of the item at `url`.
fn relations_of(items: &[Recorded], url: &str) -> Vec<Relation> {
    (items.iter())
        .filter(|item| item.url.url() == url)
        .map(|item| item.relation)
        .collect()
}

/// The URL of an item of `kind` at `url`, read as that kind.
fn item_url(kind: LinkKind, url: &str) -> rusqlite::Result<ItemRef> {
    ItemRef::parse_kind(kind, url).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, error.into())
    })
}

/// `rows`' items by their creation, then by the order of their rows.
fn in_order(mut rows: Vec<((UnixTime, i64), Recorded)>) -> Vec<Recorded> {
    rows.sort_by_key(|(order, _)| *order);
    rows.into_iter().map(|(_, item)| item).collect()
}

fn details(
    db: &Connection,
    id: &SpaceId,
    relation: Relation,
    url: &str,
) -> Result<Option<Details>> {
    Ok(db
        .query_row(
            "SELECT record FROM space_item_details WHERE space_id=?1 AND relation=?2 AND url=?3",
            params![id, relation, url],
            |row| row.get::<_, Json<ItemRecord>>(0),
        )
        .optional()?
        .map(Json::into_inner))
}

fn keep(
    db: &Write<'_>,
    id: &SpaceId,
    relation: Relation,
    url: &str,
    details: Details,
) -> Result<()> {
    db.execute(
        "INSERT INTO space_item_details(space_id,relation,url,record) VALUES (?1,?2,?3,?4)
         ON CONFLICT(space_id,relation,url) DO UPDATE SET record=excluded.record",
        params![id, relation, url, Json::<ItemRecord>::new(details)],
    )?;
    Ok(())
}

/// Record `relation` of the `kind` item at `url` at `now`, keeping a first
/// record and filling in a newly known `title`. Returns whether the record
/// is new.
pub fn record(
    db: &Write<'_>,
    id: &SpaceId,
    (relation, kind, url): (Relation, LinkKind, &str),
    title: Option<&str>,
    now: UnixTime,
) -> Result<bool> {
    let added = db.execute(
        "INSERT INTO space_items(space_id,relation,kind,url) VALUES (?1,?2,?3,?4)
         ON CONFLICT DO NOTHING",
        params![id, relation, kind, url],
    )? == 1;
    let kept = match added {
        true => None,
        false => details(db, id, relation, url)?,
    };
    keep(db, id, relation, url, recorded(kept, title, now))?;
    Ok(added)
}

/// The details of an item recorded at `now` with `title`, where known:
/// what an earlier record `kept`, with a newly known title, else new ones.
fn recorded(kept: Option<Details>, title: Option<&str>, now: UnixTime) -> Details {
    let title = title.map(str::to_owned);
    match kept {
        Some(kept) => Details {
            title: title.or(kept.title),
            ..kept
        },
        None => Details {
            title,
            created_at: now,
        },
    }
}

/// Take `title` as the title of each relation the space `id` records of
/// the item at `url`.
pub fn retitle(db: &Write<'_>, id: &SpaceId, url: &str, title: &str) -> Result<()> {
    for relation in relations_of(&of_space(db, id)?, url) {
        if let Some(kept) = details(db, id, relation, url)? {
            let title = Some(title.to_owned());
            keep(db, id, relation, url, Details { title, ..kept })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
