//! The filling of migration 14: the issues and PRs that blockers moved
//! into sections by migration 13 name are queued for their "Blocks"
//! sections, where they are of the repository of the assigned issue the
//! blocker holds back, as Shoal writes those sections.
use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use shoal_forge_types::items::reference::ItemRef;

pub(super) fn queue(db: &Connection) -> Result<()> {
    let records = db
        .prepare("SELECT record FROM space_blockers")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut queueing =
        db.prepare("INSERT OR IGNORE INTO blocker_section_items(item) VALUES (?1)")?;
    for record in records {
        if let Some(item) = blocking_item(&record) {
            queueing.execute([item.url()])?;
        }
    }
    Ok(())
}

/// The issue or PR the blocker `record` names, when a section lists it and
/// the item is of its assigned issue's repository.
fn blocking_item(record: &str) -> Option<ItemRef> {
    let record: Value = serde_json::from_str(record).ok()?;
    if !matches!(record["kind"].as_str(), Some("issue" | "pr")) {
        return None;
    }
    let issue: ItemRef = record["recorded"]["section"]["issue"]
        .as_str()?
        .parse()
        .ok()?;
    let item: ItemRef = record["target"].as_str()?.parse().ok()?;
    item.belongs_to(issue.repository()).is_ok().then_some(item)
}
