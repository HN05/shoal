//! Every trigger that records events, each fired once: what it records,
//! and that each record decodes and encodes back to itself.
use super::*;
use anyhow::Context as _;
use serde_json::{Value, json};

/// A trigger's case: the rows it starts from, the change that fires it,
/// and part of each event the change records, in order.
struct Case {
    trigger: &'static str,
    setup: &'static str,
    fire: &'static str,
    recorded: Vec<Value>,
}

/// The fixture: the workspaces `base` and `work`, which builds on `base`
/// and is below the chat `chat`.
fn fixture() -> Result<Connection> {
    let db = migrated()?;
    db.execute_batch(
        "BEGIN;
         INSERT INTO repositories(id,number,path,record) VALUES ('repo',1,'/repo','{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":\"/repo\",\"shared_url\":null}');
         INSERT INTO spaces(id,repository_id,record) VALUES ('chat',NULL,'{\"name\":\"planner\",\"created_at\":0}');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('base','/base','api','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,record) VALUES ('base','repo','{\"name\":\"api\",\"created_at\":0}');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,base_workspace_id)
             VALUES ('work','/work','fix','ready','abc','/admin','base');
         INSERT INTO spaces(id,repository_id,record) VALUES ('work','repo','{\"name\":\"fix\",\"created_at\":0}');
         COMMIT;",
    )?;
    Ok(db)
}

const FILE: &str = r#"INSERT INTO space_files(id,space_id,repository_id,path,attached_by,parent_id,
        record)
    VALUES (7,'work','repo','/files/notes.md','{"kind":"user"}',
        '00000000-0000-0000-0000-000000000000',
        '{"space":"fix","source":"added","name":"notes.md","bytes":3,"created_at":1}');"#;

fn cases() -> Vec<Case> {
    let file = json!({"id": 7, "space": {"id": "work", "name": "fix"},
        "source": "added", "name": "notes.md", "path": "/files/notes.md", "bytes": 3,
        "created_at": 1, "attached_by": {"kind": "user"}});
    let case = |trigger, setup, fire, recorded| Case {
        trigger,
        setup,
        fire,
        recorded,
    };
    vec![
        case(
            "file_added",
            "",
            FILE,
            vec![
                json!({"space_id": "work", "kind": "file_added", "repository_id": "repo",
                "file": file}),
            ],
        ),
        case(
            "file_removed",
            FILE,
            "DELETE FROM space_files",
            vec![
                json!({"space_id": "work", "kind": "file_removed", "repository_id": "repo",
                "file": file}),
            ],
        ),
    ]
}

/// The journal's records after `after`, as JSON.
fn records_after(db: &Connection, after: i64) -> Result<Vec<Value>> {
    (crate::test_support::journal::entries(db)?.into_iter())
        .filter(|entry| entry.sequence.get() > after)
        .map(|entry| Ok(serde_json::to_value(&entry.record)?))
        .collect()
}

/// Whether `record` holds each field of `part` with its value.
fn holds(record: &Value, part: &Value) -> bool {
    (part.as_object().unwrap().iter()).all(|(field, value)| &record[field] == value)
}

fn newest_id(db: &Connection) -> Result<i64> {
    Ok(crate::log::last_sequence(db)?.get())
}

/// The triggers whose SQL records events.
fn recording_triggers(db: &Connection) -> Result<Vec<String>> {
    let mut statement = db.prepare(
        "SELECT name FROM sqlite_schema WHERE type='trigger'
            AND (sql LIKE '%journal_append(%' OR sql LIKE '%journal_amend_created_base(%')
            ORDER BY name",
    )?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[test]
fn each_trigger_that_records_events_has_a_case() -> Result<()> {
    let triggers = cases().into_iter().map(|case| case.trigger);
    let mut covered: Vec<_> = triggers.map(str::to_owned).collect();
    covered.sort();
    // A trigger may have several cases, such as for each change it records.
    covered.dedup();
    assert_eq!(covered, recording_triggers(&fixture()?)?);
    Ok(())
}

#[test]
fn each_trigger_records_its_events_as_shoal_s_types_encode_them() -> Result<()> {
    for case in cases() {
        let db = fixture()?;
        records_after(&db, 0)?;
        db.execute_batch(case.setup)
            .with_context(|| format!("set up {}", case.trigger))?;
        let before = newest_id(&db)?;
        db.execute_batch(case.fire)
            .with_context(|| format!("fire {}", case.trigger))?;
        let recorded = records_after(&db, before)?;
        assert_eq!(
            recorded.len(),
            case.recorded.len(),
            "{}: {recorded:#?}",
            case.trigger
        );
        for (record, part) in recorded.iter().zip(&case.recorded) {
            assert!(
                holds(record, part),
                "{}: {record:#} lacks {part:#}",
                case.trigger
            );
        }
    }
    Ok(())
}

#[test]
fn a_kind_the_journal_does_not_know_fails_the_statement() -> Result<()> {
    let db = fixture()?;
    let call = |sql: &str| db.query_row(sql, [], |_| Ok(()));
    let unknown = call("SELECT journal_append('deleted','work',json_object())");
    let error = format!("{:#}", unknown.unwrap_err());
    assert!(error.contains("unknown event kind deleted"), "{error}");
    let unexpected = call("SELECT journal_append('renamed','work',json_object('name','retry'))");
    let error = format!("{:#}", unexpected.unwrap_err());
    assert!(error.contains("invalid trigger source"), "{error}");
    Ok(())
}
