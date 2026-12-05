use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;

use super::*;
use crate::{
    log::{
        Change, NewEntry, Query, append, entries,
        pack::tests::{NOW, pack_at},
    },
    test_support,
};

const DAY: i64 = 24 * 60 * 60;

/// Journal entries of two kinds and an edit, on a day packing at [`NOW`]
/// packs and on one it leaves in rows.
fn logged() -> Result<Connection> {
    let mut db = test_support::migrated()?;
    let worker = SpaceId::from("worker");
    let tx = test_support::write(&mut db)?;
    for day in [27, 30] {
        let entries = [
            (
                "removed",
                json!({"kind": "removed", "name": format!("day {day}")}),
            ),
            (
                "renamed",
                json!({"kind": "renamed", "name": format!("day {day}")}),
            ),
        ];
        for (kind, value) in &entries {
            let entry = NewEntry {
                at: UnixTime::from_seconds(day * DAY),
                space: Some(&worker),
                thread: None,
                change: Change::Journal { kind, value },
            };
            append(&tx, &entry)?;
        }
        let edit = json!({"kind": "removed", "name": "an edit"});
        let entry = NewEntry {
            at: UnixTime::from_seconds(day * DAY),
            space: Some(&worker),
            thread: None,
            change: Change::Edit(&edit),
        };
        append(&tx, &entry)?;
    }
    tx.commit()?;
    pack_at(&mut db, NOW)?;
    Ok(db)
}

/// Every entry's kind and body, in sequence order.
fn bodies(db: &Connection) -> Result<Vec<(Option<String>, Value)>> {
    let all = entries(db, &Query::after(crate::log::Sequence::START, 100))?;
    (all.into_iter())
        .map(|entry| {
            let body = entry.body.map(|body| body.json()).transpose()?;
            Ok((entry.header.kind, body.unwrap_or_default()))
        })
        .collect()
}

#[test]
fn a_rewrite_changes_the_bodies_of_its_class_in_rows_and_blocks() -> Result<()> {
    let db = logged()?;
    let blocks: i64 = db.query_row("SELECT count(*) FROM log_blocks", [], |row| row.get(0))?;
    assert!(blocks > 0, "packing made no block");

    rewrite(&db, EntryClass::Journal, |kind, mut body| {
        if kind != Some("removed") {
            return Ok(None);
        }
        body["parent"] = Value::Null;
        Ok(Some(body))
    })?;

    let removed = |name: &str| json!({"kind": "removed", "name": name, "parent": null});
    let renamed = |name: &str| json!({"kind": "renamed", "name": name});
    let edit = json!({"kind": "removed", "name": "an edit"});
    let kind = |kind: &str| Some(kind.to_owned());
    assert_eq!(
        bodies(&db)?,
        [
            (kind("removed"), removed("day 27")),
            (kind("renamed"), renamed("day 27")),
            (None, edit.clone()),
            (kind("removed"), removed("day 30")),
            (kind("renamed"), renamed("day 30")),
            (None, edit),
        ]
    );
    Ok(())
}
