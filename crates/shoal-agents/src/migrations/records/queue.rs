use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Map, Value, json};
use shoal_store::{Key, kind_ids, kinds::put_moved};

use super::{Moved, text};

const BLOCKERS: &str = "agent_queue_blockers";

fn by_id(record: &Map<String, Value>) -> Result<Key> {
    Ok(Key::new(text(record, "id")?))
}

const FAILED_LAUNCHES: Moved = Moved {
    kind: "failed_launches",
    rows: "SELECT id,space_id,repository_id,nullif(issue_labels,'[]') AS record_issue_labels,
            plan AS record_plan,env AS record_env,narrowing AS record_narrowing,priority,
            source AS record_source,record
        FROM failed_launches",
    key: by_id,
    space: Some("space_id"),
};

pub(crate) fn move_into_records(db: &Connection) -> Result<()> {
    move_blockers(db)?;
    FAILED_LAUNCHES.run(db)
}

fn move_blockers(db: &Connection) -> Result<()> {
    let mut statement =
        db.prepare("SELECT entry_id,kind,target FROM agent_queue_blockers ORDER BY rowid")?;
    let mut rows = statement.query([])?;
    let mut number = 0;
    while let Some(row) = rows.next()? {
        number += 1;
        let entry: String = row.get(0)?;
        let blocker = json!({
            "entry_id": entry,
            "number": number,
            "kind": row.get::<_, String>(1)?,
            "target": row.get::<_, String>(2)?,
        });
        let key = Key::of(&[&entry, &format!("{number:020}")]);
        put_moved(db, BLOCKERS, &key, None, &blocker)?;
    }
    match number {
        0 => Ok(()),
        last => kind_ids::moved(db, BLOCKERS, last),
    }
}
