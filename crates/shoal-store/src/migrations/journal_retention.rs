use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::Deserialize;
use shoal_ids::space_ids::SpaceId;

use crate::log::{self, EntryClass, Query};

pub(super) fn record_deletions(db: &Connection) -> Result<()> {
    let kept = crate::state::load::kept(db)?;
    let live = kept.records.get("spaces");
    for id in journal_spaces(db)? {
        let key = crate::Key::new(id.as_str());
        if id.is_built_in() || live.is_some_and(|spaces| spaces.contains_key(&key)) {
            continue;
        }
        let event = removal_or_last(db, &id)?;
        let source: Source = event.body.context("journal entry has no body")?.decode()?;
        let deletion = serde_json::json!({
            "space_id": id,
            "repository_id": source.repository_id,
            "removed_at": event.header.at,
        });
        crate::kinds::put_moved(db, "journal_retention", &key, Some(&id), &deletion)?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct Source {
    repository_id: Option<String>,
}

fn journal_spaces(db: &Connection) -> Result<Vec<SpaceId>> {
    let mut statement = db.prepare(
        "SELECT space FROM log WHERE space IS NOT NULL AND class='journal'
         UNION SELECT space FROM log_blocks WHERE space IS NOT NULL AND class='journal'",
    )?;
    let spaces = statement.query_map([], |row| row.get(0))?;
    Ok(spaces.collect::<rusqlite::Result<_>>()?)
}

fn removal_or_last(db: &Connection, id: &SpaceId) -> Result<log::Entry> {
    let mut query = Query {
        space: Some(id.clone()),
        class: Some(EntryClass::Journal),
        kinds: Some(vec!["removed".into()]),
        ..Query::newest(1)
    };
    if let Some(removal) = log::entries(db, &query)?.pop() {
        return Ok(removal);
    }
    query.kinds = None;
    log::entries(db, &query)?
        .pop()
        .with_context(|| format!("missing journal of {id}"))
}
