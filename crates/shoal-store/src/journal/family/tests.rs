use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;

use super::{created, leaving, relinked};

/// The workspaces `base` and `work`, which builds on `base` and is below
/// the chat `chat`, with nothing journaled yet.
fn fixture() -> Result<Connection> {
    let db = crate::test_support::migrated()?;
    db.execute_batch(
        "BEGIN;
         INSERT INTO repositories(id,number,path,record) VALUES ('repo',1,'/repo','{\"source\":\"/repo\",\"last_used\":1,\"workspaces_dir\":\"/repo\",\"shared_url\":null}');
         INSERT INTO spaces(id,repository_id,record) VALUES ('chat',NULL,'{\"name\":\"planner\",\"created_at\":0}');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('base','/base','api','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,record) VALUES ('base','repo','{\"name\":\"api\",\"created_at\":0}');
         INSERT INTO space_parents(space_id,parent_id) VALUES ('work','chat');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,base_workspace_id)
             VALUES ('work','/work','fix','ready','abc','/admin','base');
         INSERT INTO spaces(id,repository_id,record) VALUES ('work','repo','{\"name\":\"fix\",\"created_at\":0}');
         COMMIT;",
    )?;
    crate::test_support::journal::clear(&db)?;
    Ok(db)
}

/// Each journaled event as JSON, without the fields every event has and
/// those it leaves empty.
fn journaled(db: &Connection) -> Result<Vec<Value>> {
    (crate::test_support::journal::entries(db)?.into_iter())
        .filter(|entry| entry.space_event().is_some())
        .map(|entry| {
            let mut event = serde_json::to_value(&entry.record)?;
            let fields = event.as_object_mut().unwrap();
            fields.retain(|field, value| {
                !value.is_null() && !["name", "repository_id", "worktree"].contains(&field.as_str())
            });
            Ok(event)
        })
        .collect()
}

#[test]
fn a_creation_records_itself_its_readiness_and_its_parent_s_new_child() -> Result<()> {
    let db = fixture()?;
    db.execute_batch(
        "BEGIN;
         INSERT INTO space_parents(space_id,parent_id) VALUES ('next','work');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,base_workspace_id,
             base_ref)
             VALUES ('next','/next','next','ready','abc','/admin','work','refs/heads/fix');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('next','repo','{\"name\":\"next\",\"created_at\":0}');
         COMMIT;",
    )?;

    created(&db, &SpaceId::from("next"))?;

    assert_eq!(
        journaled(&db)?,
        [
            json!({"space_id": "next", "kind": "created", "base_ref": "refs/heads/fix",
                "base_workspace": {"id": "work", "name": "fix", "branch": "fix"},
                "parent": {"id": "work", "name": "fix", "worktree": {"branch": "fix"}}}),
            json!({"space_id": "next", "kind": "ready"}),
            json!({"space_id": "work", "kind": "child_created",
                "child": {"id": "next", "name": "next", "worktree": {"branch": "next"}}}),
        ]
    );
    Ok(())
}

#[test]
fn a_space_below_space_0_tells_no_parent() -> Result<()> {
    let db = fixture()?;
    db.execute(
        "INSERT INTO spaces(id,record) VALUES ('top','{\"name\":\"top\",\"created_at\":0}')",
        [],
    )?;

    created(&db, &SpaceId::from("top"))?;

    assert_eq!(
        journaled(&db)?,
        [json!({"space_id": "top", "kind": "created"})]
    );
    Ok(())
}

#[test]
fn a_space_that_leaves_tells_its_parent() -> Result<()> {
    let db = fixture()?;

    leaving(&db, &SpaceId::from("work"))?;

    assert_eq!(
        journaled(&db)?,
        [json!({"space_id": "chat", "kind": "child_removed",
            "child": {"id": "work", "name": "fix", "worktree": {"branch": "fix"}}})]
    );
    Ok(())
}

/// The parent each `parent_changed` event `db` journaled names.
fn moves(db: &Connection) -> Result<Vec<Value>> {
    Ok((journaled(db)?.into_iter())
        .filter(|event| event["kind"] == "parent_changed")
        .map(|event| json!({"space_id": event["space_id"], "parent": event["parent"]}))
        .collect())
}

#[test]
fn a_first_link_below_another_space_records_the_move() -> Result<()> {
    let db = fixture()?;
    db.execute(
        "INSERT INTO space_parents(space_id,parent_id) VALUES ('base','chat')",
        [],
    )?;

    relinked(&db, &SpaceId::from("base"), None)?;

    assert_eq!(
        moves(&db)?,
        [json!({"space_id": "base", "parent": {"id": "chat", "name": "planner"}})]
    );
    Ok(())
}

#[test]
fn a_first_link_below_space_0_records_nothing() -> Result<()> {
    let db = fixture()?;
    db.execute(
        "INSERT INTO space_parents(space_id,parent_id) VALUES (?1,?2)",
        [&SpaceId::from("base"), &SpaceId::root()],
    )?;

    relinked(&db, &SpaceId::from("base"), None)?;

    assert!(moves(&db)?.is_empty());
    Ok(())
}

#[test]
fn a_link_to_another_parent_records_the_move() -> Result<()> {
    let db = fixture()?;
    db.execute(
        "UPDATE space_parents SET parent_id='base' WHERE space_id='work'",
        [],
    )?;

    relinked(&db, &SpaceId::from("work"), Some(&SpaceId::from("chat")))?;

    assert_eq!(
        moves(&db)?,
        [json!({"space_id": "work",
            "parent": {"id": "base", "name": "api", "worktree": {"branch": "api"}}})]
    );
    Ok(())
}

#[test]
fn a_link_to_space_0_records_a_move_to_no_parent() -> Result<()> {
    let db = fixture()?;
    db.execute(
        "UPDATE space_parents SET parent_id=?1 WHERE space_id='work'",
        [&SpaceId::root()],
    )?;

    relinked(&db, &SpaceId::from("work"), Some(&SpaceId::from("chat")))?;

    assert_eq!(moves(&db)?, [json!({"space_id": "work", "parent": null})]);
    Ok(())
}

#[test]
fn a_link_that_stays_records_nothing() -> Result<()> {
    let db = fixture()?;

    relinked(&db, &SpaceId::from("work"), Some(&SpaceId::from("chat")))?;

    assert!(moves(&db)?.is_empty());
    Ok(())
}
