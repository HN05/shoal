//! The titles of a space's assigned PRs, which lists and pickers show.
use shoal_store::Write;
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::records::Json;

use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;

shoal_store::stored_record! {
    /// An assigned PR's title, beside its space and its URL.
    TitleRecord(StoredTitle) in space_pr_titles.record;
    schema = crate::SCHEMA;
    samples = tests::titles();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredTitle {
    title: String,
}

/// Record `title` as the assigned PR `url`'s.
pub fn record(db: &Write<'_>, id: &SpaceId, url: &str, title: &str) -> Result<()> {
    let record = Json::<TitleRecord>::new(StoredTitle {
        title: title.to_owned(),
    });
    db.execute(
        "INSERT INTO space_pr_titles(space_id,url,record) VALUES (?1,?2,?3)
         ON CONFLICT(space_id,url) DO UPDATE SET record=excluded.record",
        rusqlite::params![id, url, record],
    )?;
    Ok(())
}

/// Record `title`, which the forge reports for `url`, as its title when the
/// space assigns that PR.
pub fn refresh(db: &Write<'_>, id: &SpaceId, url: &str, title: &str) -> Result<()> {
    if super::watched_prs(db, id)?.iter().any(|pr| pr.url() == url) {
        record(db, id, url, title)?;
    }
    Ok(())
}

/// Forget the titles of the PRs `urls`, which the space no longer assigns.
pub fn forget(db: &Write<'_>, id: &SpaceId, urls: &[ItemRef]) -> Result<()> {
    for url in urls {
        db.execute(
            "DELETE FROM space_pr_titles WHERE space_id=?1 AND url=?2",
            rusqlite::params![id, url.url()],
        )?;
    }
    Ok(())
}

/// The titles of the space's assigned PRs by URL.
pub fn of_space(db: &Connection, id: &SpaceId) -> rusqlite::Result<HashMap<String, String>> {
    db.prepare_cached("SELECT url,record FROM space_pr_titles WHERE space_id=?1")?
        .query_map([id], |row| {
            let stored = row.get::<_, Json<TitleRecord>>(1)?.into_inner();
            Ok((row.get(0)?, stored.title))
        })?
        .collect()
}

#[cfg(test)]
mod tests;
