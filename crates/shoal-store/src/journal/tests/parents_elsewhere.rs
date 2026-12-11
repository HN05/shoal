//! The events that name a parent another joined machine runs, which this
//! machine knows only from what its link keeps.
use super::*;
use serde_json::{Value, json};

const LISTED: &str = r#"{"elsewhere":{"name":"Plan the release"}}"#;

/// The parent that each `kind` event `journaled` records, as JSON.
fn parents_of(db: &Connection, kind: &str) -> Result<Vec<Value>> {
    Ok((journaled(db)?.into_iter())
        .filter(|event| event.kind().as_str() == kind)
        .map(|event| serde_json::to_value(&event).map(|event| event["parent"].clone()))
        .collect::<serde_json::Result<_>>()?)
}

#[test]
fn a_creation_below_a_parent_elsewhere_names_it_as_its_link_keeps_it() -> Result<()> {
    let db = spaces()?;
    // One transaction, as a creation records the link before its space.
    db.execute_batch(&format!(
        "BEGIN;
         INSERT INTO space_parents(space_id,parent_id,record) VALUES ('next','away','{LISTED}');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('next','/next','next','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('next','repo','{{\"name\":\"next\",\"created_at\":0}}');
         COMMIT;"
    ))?;
    created(&db, &SpaceId::from("next"))?;
    let away = json!({"id": "away", "name": "Plan the release"});
    assert_eq!(parents_of(&db, "created")?, [away]);
    Ok(())
}

#[test]
fn a_move_below_a_parent_elsewhere_records_a_change_that_names_it() -> Result<()> {
    let db = spaces()?;
    db.execute(
        "INSERT INTO space_parents(space_id,parent_id) VALUES ('work','base')",
        [],
    )?;
    relinked(&db, &SpaceId::from("work"), None)?;
    db.execute(
        "UPDATE space_parents SET parent_id='away',record=?1 WHERE space_id='work'",
        [LISTED],
    )?;
    relinked(&db, &SpaceId::from("work"), Some(&SpaceId::from("base")))?;
    let base = json!({"id": "base", "name": "api", "worktree": {"branch": "api"}});
    let away = json!({"id": "away", "name": "Plan the release"});
    assert_eq!(parents_of(&db, "parent_changed")?, [base, away]);
    Ok(())
}

#[test]
fn a_parent_elsewhere_that_its_link_keeps_nothing_of_goes_unnamed() -> Result<()> {
    let db = spaces()?;
    db.execute(
        "INSERT INTO space_parents(space_id,parent_id) VALUES ('work','away')",
        [],
    )?;
    relinked(&db, &SpaceId::from("work"), None)?;
    assert_eq!(parents_of(&db, "parent_changed")?, [Value::Null]);
    Ok(())
}
