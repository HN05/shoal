//! Migrations 391 and 392: each conversion becomes an operation of the
//! spaces' operations table, whose state says where it stands.
use super::*;
use serde_json::{Value, json};

/// A conversion as migration 390 left it: its space, target, preparation
/// and record.
type Conversion = (&'static str, &'static str, Option<&'static str>, Value);

/// Each operation's subject, kind, state and record after migrating
/// `conversions` through migration 392.
fn migrated(conversions: &[Conversion]) -> Result<Vec<(String, String, String, Value)>> {
    let mut db = at_floor()?;
    for (id, ..) in conversions {
        db.execute(
            "INSERT INTO spaces(id,kind,name) VALUES (?1,'chat',?1)",
            [id],
        )?;
    }
    migrate_to(&mut db, 390)?;
    for (id, target, preparation, record) in conversions {
        db.execute(
            "INSERT INTO space_conversions(space_id,target,preparation,record)
                VALUES (?1,?2,?3,?4)",
            rusqlite::params![id, target, preparation, record.to_string()],
        )?;
    }
    migrate_to(&mut db, 392)?;
    let mut statement =
        db.prepare("SELECT subject,kind,state,record FROM space_operations ORDER BY subject")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    rows.map(|row| {
        let (subject, kind, state, record) = row?;
        Ok((subject, kind, state, serde_json::from_str(&record)?))
    })
    .collect()
}

fn workspace(extra: Value) -> Value {
    let mut record = json!({"mode": "worker", "chat": {"id": "c", "mode": "chat"},
        "execution": "e1"});
    let fields = record.as_object_mut().expect("an object");
    fields.extend(extra.as_object().cloned().unwrap_or_default());
    record
}

#[test]
fn each_conversion_becomes_an_operation_in_the_state_it_reached() -> Result<()> {
    let chat = json!({"chat": {"agent": "claude", "execution": "e2", "mode": "chat",
        "narrowing": {}, "origin": null}, "held": true});
    let agent = json!({"execution": "e3", "taking": {"agent": "codex", "mode": "worker",
        "model": {}, "narrowing": {}}});
    let migrated = migrated(&[
        ("a", "workspace", None, workspace(json!({}))),
        ("b", "workspace", Some("op-1"), workspace(json!({}))),
        (
            "c",
            "workspace",
            Some("op-2"),
            workspace(json!({"prepared": true, "hook_failure": "exit 1"})),
        ),
        ("d", "chat", None, chat.clone()),
        ("e", "agent", None, agent.clone()),
    ])?;
    let expected = [
        ("a", "to_workspace", "creating", workspace(json!({}))),
        (
            "b",
            "to_workspace",
            "preparing",
            workspace(json!({"preparation": "op-1"})),
        ),
        (
            "c",
            "to_workspace",
            "prepared",
            workspace(json!({"preparation": "op-2", "hook_failure": "exit 1"})),
        ),
        ("d", "to_chat", "waiting", chat),
        ("e", "to_agent", "waiting", agent),
    ]
    .map(|(subject, kind, state, record)| {
        (
            subject.to_owned(),
            kind.to_owned(),
            state.to_owned(),
            record,
        )
    });
    assert_eq!(migrated, expected);
    Ok(())
}
