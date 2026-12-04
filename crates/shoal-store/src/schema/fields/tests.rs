use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};

use super::{EACH, FieldEdit};
use crate::schema::{Floor, Schema, Step, migrate, versions};

const EDITS: &[FieldEdit] = &[
    FieldEdit::rename("notes", "record", &["source", "url"], "link"),
    FieldEdit::drop("notes", "record", &["legacy"]),
    FieldEdit::rename("notes", "record", &["parts", EACH, "size"], "bytes"),
    FieldEdit::value("notes", "record", &["kinds"], "old", "new"),
];

/// A schema whose second version renames and drops fields of its records.
static FIELDED: Schema = Schema {
    name: "fielded",
    package: "crates/shoal-store",
    version: 2,
    floor: Floor::At(1),
    migrations: &[(
        2,
        "-- The step edits the records.",
        Some(Step::Fields(EDITS)),
    )],
    rebuilds: &[],
    generated: "",
    handed_over: &[],
};

/// A database at [`FIELDED`]'s first version that holds `records`, keyed by
/// their position, and counts the rows each update changes.
fn at_first_version(records: &[Value]) -> Result<Connection> {
    let db = Connection::open_in_memory()?;
    db.execute_batch(
        "CREATE TABLE notes (
            id INTEGER PRIMARY KEY,
            record TEXT NOT NULL CHECK (json_valid(record))
        ) WITHOUT ROWID;
        CREATE TABLE updates (id INTEGER NOT NULL);
        CREATE TRIGGER note_updated AFTER UPDATE ON notes BEGIN
            INSERT INTO updates(id) VALUES (new.id);
        END;",
    )?;
    for (id, record) in (0_i64..).zip(records) {
        let record = record.to_string();
        db.execute("INSERT INTO notes(id,record) VALUES (?1,?2)", (id, record))?;
    }
    versions::record(&db, FIELDED.name, 1)?;
    Ok(db)
}

/// The records `db` holds, in order of their keys.
fn records(db: &Connection) -> Result<Vec<Value>> {
    let mut statement = db.prepare("SELECT record FROM notes ORDER BY id")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let texts = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(texts
        .iter()
        .map(|text| serde_json::from_str(text))
        .collect::<serde_json::Result<_>>()?)
}

/// The keys of the rows that updates changed.
fn updated(db: &Connection) -> Result<Vec<i64>> {
    let mut statement = db.prepare("SELECT id FROM updates ORDER BY id")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn a_migration_renames_and_drops_fields_only_of_the_records_that_hold_them() -> Result<()> {
    let mut db = at_first_version(&[
        json!({"source": {"url": "https://a", "kind": "pr"}, "legacy": 1, "name": "a"}),
        json!({"source": {"kind": "branch"}, "name": "b"}),
        json!({"source": "local", "name": "c"}),
        json!({"legacy": null}),
    ])?;
    migrate::migrate_registered(&mut db, &[&FIELDED])?;
    assert_eq!(
        records(&db)?,
        [
            json!({"source": {"link": "https://a", "kind": "pr"}, "name": "a"}),
            json!({"source": {"kind": "branch"}, "name": "b"}),
            json!({"source": "local", "name": "c"}),
            json!({}),
        ]
    );
    assert_eq!(updated(&db)?, [0, 0, 3]);
    assert_eq!(versions::recorded(&db)?.get(FIELDED.name), Some(&2));
    Ok(())
}

#[test]
fn a_rename_onto_a_field_the_record_holds_fails_the_migration() -> Result<()> {
    let held = json!({"source": {"url": "https://a", "link": "https://b"}});
    let mut db = at_first_version(std::slice::from_ref(&held))?;
    let error = migrate::migrate_registered(&mut db, &[&FIELDED]).unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("both url and link"), "{error}");
    assert_eq!(records(&db)?, [held]);
    assert_eq!(versions::recorded(&db)?.get(FIELDED.name), Some(&1));
    Ok(())
}

#[test]
fn a_path_through_an_array_edits_the_field_of_each_item() -> Result<()> {
    let mut db = at_first_version(&[
        json!({"parts": [{"size": 1}, {"name": "a"}, "plain", {"size": 2}]}),
        json!({"parts": {"size": 3}}),
    ])?;
    migrate::migrate_registered(&mut db, &[&FIELDED])?;
    assert_eq!(
        records(&db)?,
        [
            json!({"parts": [{"bytes": 1}, {"name": "a"}, "plain", {"bytes": 2}]}),
            json!({"parts": {"size": 3}}),
        ]
    );
    assert_eq!(updated(&db)?, [0]);
    Ok(())
}

#[test]
fn a_value_rename_changes_the_value_and_the_items_that_match() -> Result<()> {
    let mut db = at_first_version(&[
        json!({"kinds": "old"}),
        json!({"kinds": ["new", "old", "other", 1]}),
        json!({"kinds": ["other"], "old": "old"}),
    ])?;
    migrate::migrate_registered(&mut db, &[&FIELDED])?;
    assert_eq!(
        records(&db)?,
        [
            json!({"kinds": "new"}),
            json!({"kinds": ["new", "new", "other", 1]}),
            json!({"kinds": ["other"], "old": "old"}),
        ]
    );
    assert_eq!(updated(&db)?, [0, 1]);
    Ok(())
}

mod properties;
