//! The rows of `space_review`: each mark's space, item and kind, which SQL
//! keys or checks, and the record of when it was made.
use anyhow::Result;
use rusqlite::{Connection, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::forge::items::link::ItemKind;
use crate::forge::items::reference::ItemRef;
use crate::model::ReviewMark;
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a ready mark keeps beside its space, item and kind.
    MarkRecord(StoredMark) in space_review.record;
    samples = tests::marks();
}

/// What a mark's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
struct StoredMark {
    created_at: UnixTime,
}

/// The marks of the space `id`, oldest first.
pub(super) fn list(db: &Connection, id: &SpaceId) -> Result<Vec<ReviewMark>> {
    let marks = db
        .prepare_cached("SELECT url,kind,record FROM space_review WHERE space_id=?1")?
        .query_map([id], review_mark)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(oldest_first(marks))
}

/// `marks` by when they were made, then by item.
fn oldest_first(mut marks: Vec<ReviewMark>) -> Vec<ReviewMark> {
    let item = |mark: &ReviewMark| {
        mark.url
            .as_ref()
            .map_or_else(String::new, ToString::to_string)
    };
    marks.sort_by_cached_key(|mark| (mark.created_at, item(mark)));
    marks
}

/// Mark `url` of the space `id`, or the space itself for none, ready at
/// `created_at`, replacing an earlier mark of it.
pub(super) fn mark(
    tx: &Write<'_>,
    id: &SpaceId,
    url: Option<&ItemRef>,
    kind: Option<ItemKind>,
    created_at: UnixTime,
) -> Result<()> {
    tx.execute(
        "INSERT INTO space_review(space_id,url,kind,record) VALUES (?1,?2,?3,?4)
         ON CONFLICT(space_id,url) DO UPDATE SET record=excluded.record",
        params![
            id,
            url.map_or("", ItemRef::url),
            kind,
            Json::<MarkRecord>::new(StoredMark { created_at })
        ],
    )?;
    Ok(())
}

/// Withdraw the marks of `urls` of the space `id`, the empty URL naming
/// the space's own mark.
pub(super) fn delete(db: &Write<'_>, id: &SpaceId, urls: &[String]) -> Result<()> {
    db.execute(
        "DELETE FROM space_review WHERE space_id=?1
         AND url IN (SELECT value FROM json_each(?2))",
        params![id, serde_json::to_string(urls)?],
    )?;
    Ok(())
}

fn review_mark(row: &Row<'_>) -> rusqlite::Result<ReviewMark> {
    let url: String = row.get("url")?;
    let kind: Option<ItemKind> = row.get("kind")?;
    let url = (!url.is_empty())
        .then(|| match kind {
            Some(kind) => ItemRef::parse_kind(kind.into(), &url),
            None => url.parse::<ItemRef>(),
        })
        .transpose()
        .map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, error.into())
        })?;
    let StoredMark { created_at } = row.get::<_, Json<MarkRecord>>("record")?.into_inner();
    Ok(ReviewMark {
        kind,
        url,
        created_at,
        warnings: Vec::new(),
    })
}

#[cfg(test)]
mod tests;
