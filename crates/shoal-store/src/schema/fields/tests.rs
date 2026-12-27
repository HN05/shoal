use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};

use super::{EACH, FieldChange, FieldEdit};
use crate::schema::{Schema, Step, migrate, versions};

const EDITS: &[FieldEdit] = &[
    FieldEdit::rename("notes", "record", &["source", "url"], "link"),
    FieldEdit::drop("notes", "record", &["legacy"]),
    FieldEdit::rename("notes", "record", &["parts", EACH, "size"], "bytes"),
    FieldEdit::value("notes", "record", &["kinds"], "old", "new"),
    FieldEdit::insert("notes", "record", &["limits", "skills"], r#""deny""#),
    FieldEdit::copy("notes", "record", &["owner", "id"], "name"),
    FieldEdit {
        table: "notes",
        column: "record",
        path: &["keys"],
        change: FieldChange::Remove("gone"),
        rows: None,
    },
];

static FIELDED: Schema = Schema {
    name: "fielded",
    package: "crates/shoal-store",
    version: 2,
    floor: 1,
    migrations: &[(
        2,
        "-- The step edits the records.",
        Some(Step::Fields(EDITS)),
    )],
    rebuilds: &[],
    generated: "",
    kinds: &[],
};

/// Keyed by their position; it counts the rows each update changes.
fn at_first_version(records: &[Value]) -> Result<Connection> {
    let db = Connection::open_in_memory()?;
    db.execute_batch(
        "CREATE TABLE schema_versions (name TEXT PRIMARY KEY, version INTEGER NOT NULL);
        CREATE TABLE notes (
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

fn records(db: &Connection) -> Result<Vec<Value>> {
    let mut statement = db.prepare("SELECT record FROM notes ORDER BY id")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let texts = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(texts
        .iter()
        .map(|text| serde_json::from_str(text))
        .collect::<serde_json::Result<_>>()?)
}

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
fn an_insert_fills_the_field_only_where_its_object_lacks_it() -> Result<()> {
    let mut db = at_first_version(&[
        json!({"limits": {"push": "direct"}}),
        json!({"limits": {"skills": "direct"}}),
        json!({"other": true}),
    ])?;
    migrate::migrate_registered(&mut db, &[&FIELDED])?;
    assert_eq!(
        records(&db)?,
        [
            json!({"limits": {"push": "direct", "skills": "deny"}}),
            json!({"limits": {"skills": "direct"}}),
            json!({"other": true}),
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

#[test]
fn a_removal_takes_the_value_out_of_arrays_and_drops_the_field_that_is_it() -> Result<()> {
    let mut db = at_first_version(&[
        json!({"keys": ["gone", "kept", 1]}),
        json!({"keys": "gone", "name": "gone"}),
        json!({"keys": "kept"}),
        json!({"keys": ["kept"]}),
        json!({"name": "gone"}),
    ])?;
    migrate::migrate_registered(&mut db, &[&FIELDED])?;
    assert_eq!(
        records(&db)?,
        [
            json!({"keys": ["kept", 1]}),
            json!({"name": "gone"}),
            json!({"keys": "kept"}),
            json!({"keys": ["kept"]}),
            json!({"name": "gone"}),
        ]
    );
    assert_eq!(updated(&db)?, [0, 1]);
    Ok(())
}

#[test]
fn a_copy_adds_the_field_to_each_object_that_holds_its_source() -> Result<()> {
    let mut db = at_first_version(&[
        json!({"owner": {"kind": "team", "name": "core"}}),
        json!({"owner": {"kind": "user"}}),
        json!({"name": "top"}),
    ])?;
    migrate::migrate_registered(&mut db, &[&FIELDED])?;
    assert_eq!(
        records(&db)?,
        [
            json!({"owner": {"kind": "team", "name": "core", "id": "core"}}),
            json!({"owner": {"kind": "user"}}),
            json!({"name": "top"}),
        ]
    );
    assert_eq!(updated(&db)?, [0]);
    Ok(())
}

#[test]
fn a_copy_onto_a_field_the_record_holds_fails_the_migration() -> Result<()> {
    let held = json!({"owner": {"name": "core", "id": "other"}});
    let mut db = at_first_version(std::slice::from_ref(&held))?;
    let error = migrate::migrate_registered(&mut db, &[&FIELDED]).unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("both name and id"), "{error}");
    assert_eq!(records(&db)?, [held]);
    Ok(())
}

static LIMITED: Schema = Schema {
    migrations: &[(
        2,
        "-- The step edits the records of some rows.",
        Some(Step::Fields(&[
            FieldEdit::value("notes", "record", &["kind"], "old", "kept").only("id <> 1"),
            FieldEdit::value("notes", "record", &["kind"], "old", "new"),
        ])),
    )],
    ..FIELDED
};

#[test]
fn an_edit_limited_to_some_rows_leaves_the_others_to_the_next() -> Result<()> {
    let mut db = at_first_version(&[
        json!({"kind": "old"}),
        json!({"kind": "old"}),
        json!({"kind": "other"}),
    ])?;
    migrate::migrate_registered(&mut db, &[&LIMITED])?;
    assert_eq!(
        records(&db)?,
        [
            json!({"kind": "kept"}),
            json!({"kind": "new"}),
            json!({"kind": "other"}),
        ]
    );
    assert_eq!(updated(&db)?, [0, 1]);
    Ok(())
}

const LOG_EDITS: &[FieldEdit] = &[FieldEdit::rename(
    super::LOG,
    "journal",
    &["agent", "mode"],
    "launched_as",
)];

#[test]
fn an_edit_of_the_change_log_renames_the_field_of_its_class_s_bodies() -> Result<()> {
    let mut db = crate::test_support::migrated()?;
    let tx = crate::test_support::write(&mut db)?;
    let bodies = [
        ("agent_started", json!({"agent": {"mode": "worker"}})),
        ("renamed", json!({"name": "fix"})),
    ];
    for (kind, value) in &bodies {
        let entry = crate::log::NewEntry {
            at: shoal_protocol::time::UnixTime::from_seconds(1),
            space: None,
            thread: None,
            change: crate::log::Change::Journal { kind, value },
        };
        crate::log::append(&tx, &entry)?;
    }
    tx.commit()?;

    super::edit(&db, LOG_EDITS)?;

    let all = crate::log::Query::after(crate::log::Sequence::START, 10);
    let read: Vec<Value> = (crate::log::entries(&db, &all)?.into_iter())
        .map(|entry| entry.body.map(|body| body.json()).transpose())
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(
        read,
        [
            json!({"agent": {"launched_as": "worker"}}),
            json!({"name": "fix"}),
        ]
    );
    Ok(())
}

mod properties;
