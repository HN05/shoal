use anyhow::Result;
use rusqlite::Connection;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;

use super::{created, leaving, relinked};
use crate::Write;
use crate::parent_records::{ListedParent, ParentLink};
use crate::test_support::{migrated, seeded, write};

/// The workspaces `base` and `work`, which builds on `base` and is below
/// the chat `chat`, with nothing journaled yet.
fn fixture() -> Result<Connection> {
    let mut db = migrated()?;
    db.execute_batch(
        "BEGIN;
         INSERT INTO spaces(id,repository_id,record) VALUES ('chat',NULL,'{\"name\":\"planner\",\"created_at\":0}');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('base','/base','api','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,record) VALUES ('base','repo','{\"name\":\"api\",\"created_at\":0}');
         INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,base_workspace_id)
             VALUES ('work','/work','fix','ready','abc','/admin','base');
         INSERT INTO spaces(id,repository_id,record) VALUES ('work','repo','{\"name\":\"fix\",\"created_at\":0}');
         COMMIT;",
    )?;
    seeded(&mut db, |tx| {
        let repository =
            shoal_protocol::test_support::repository("repo", std::path::Path::new("/repo"));
        crate::test_support::seeds::repository(tx, &repository)?;
        crate::test_support::seeds::rows_recorded(tx)?;
        link(tx, "work", "chat", None);
        Ok(())
    })?;
    crate::test_support::journal::clear(&db)?;
    Ok(db)
}

/// Link the space `space` below `parent`, which `elsewhere` names when
/// another machine runs it.
fn link(tx: &Write<'_>, space: &str, parent: &str, elsewhere: Option<ListedParent>) {
    let link = ParentLink {
        space_id: space.into(),
        parent_id: parent.into(),
        elsewhere,
    };
    crate::test_support::seeds::link(tx, link);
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
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    tx.execute_batch(
        "INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir,base_workspace_id,
             base_ref)
             VALUES ('next','/next','next','ready','abc','/admin','work','refs/heads/fix');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('next','repo','{\"name\":\"next\",\"created_at\":0}');",
    )?;
    crate::test_support::seeds::rows_recorded(&tx)?;
    link(&tx, "next", "work", None);

    created(&tx, &SpaceId::from("next"))?;

    assert_eq!(
        journaled(&tx)?,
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
fn a_creation_below_a_parent_elsewhere_names_it_as_its_link_keeps_it() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    tx.execute(
        "INSERT INTO spaces(id,record) VALUES ('next','{\"name\":\"next\",\"created_at\":0}')",
        [],
    )?;
    crate::test_support::seeds::rows_recorded(&tx)?;
    let listed = ListedParent {
        name: "Plan the release".to_owned().into(),
        worktree: None,
    };
    link(&tx, "next", "away", Some(listed));

    created(&tx, &SpaceId::from("next"))?;

    assert_eq!(
        journaled(&tx)?,
        [json!({"space_id": "next", "kind": "created",
            "parent": {"id": "away", "name": "Plan the release"}})]
    );
    Ok(())
}

#[test]
fn a_top_level_space_names_space_zero_without_writing_to_its_log() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    tx.execute(
        "INSERT INTO spaces(id,record) VALUES ('top','{\"name\":\"top\",\"created_at\":0}')",
        [],
    )?;
    crate::test_support::seeds::rows_recorded(&tx)?;

    created(&tx, &SpaceId::from("top"))?;

    assert_eq!(
        journaled(&tx)?,
        [
            json!({"space_id": "top", "kind": "created", "parent": {"id": SpaceId::ROOT, "name":"user"}})
        ]
    );
    Ok(())
}

/// The kind of each event `db` journaled for the space `id`.
fn kinds_of(db: &Connection, id: &str) -> Result<Vec<Value>> {
    Ok((journaled(db)?.into_iter())
        .filter(|event| event["space_id"] == id)
        .map(|event| event["kind"].clone())
        .collect())
}

#[test]
fn a_space_recorded_again_keeps_its_first_creation() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    tx.execute(
        "INSERT INTO spaces(id,record) VALUES ('job','{\"name\":\"job\",\"created_at\":0}')",
        [],
    )?;
    crate::test_support::seeds::rows_recorded(&tx)?;
    let id = SpaceId::from("job");

    for _ in 0..3 {
        created(&tx, &id)?;
    }

    assert_eq!(kinds_of(&tx, "job")?, [json!("created")]);
    Ok(())
}

#[test]
fn a_space_recorded_again_after_its_removal_records_its_creation_again() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    tx.execute(
        "INSERT INTO spaces(id,record) VALUES ('back','{\"name\":\"back\",\"created_at\":0}')",
        [],
    )?;
    crate::test_support::seeds::rows_recorded(&tx)?;
    let id = SpaceId::from("back");

    created(&tx, &id)?;
    crate::journal::append(&tx, &id, SpaceEvent::Removed { parent: None })?;
    created(&tx, &id)?;

    assert_eq!(
        kinds_of(&tx, "back")?,
        [json!("created"), json!("removed"), json!("created")]
    );
    Ok(())
}

#[test]
fn a_space_that_leaves_tells_its_parent() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;

    leaving(&tx, &SpaceId::from("work"))?;

    assert_eq!(
        journaled(&tx)?,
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
fn a_first_link_records_the_move() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    link(&tx, "base", "chat", None);

    relinked(&tx, &SpaceId::from("base"), None)?;

    assert_eq!(
        moves(&tx)?,
        [json!({"space_id": "base", "parent": {"id": "chat", "name": "planner"}})]
    );
    Ok(())
}

#[test]
fn a_link_to_another_parent_records_the_move() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    link(&tx, "work", "base", None);

    relinked(&tx, &SpaceId::from("work"), Some(&SpaceId::from("chat")))?;

    assert_eq!(
        moves(&tx)?,
        [json!({"space_id": "work",
            "parent": {"id": "base", "name": "api", "worktree": {"branch": "api"}}})]
    );
    Ok(())
}

#[test]
fn a_move_below_a_parent_elsewhere_names_it_as_its_link_keeps_it() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    let listed = ListedParent {
        name: "Plan the release".to_owned().into(),
        worktree: None,
    };
    link(&tx, "work", "away", Some(listed));
    relinked(&tx, &SpaceId::from("work"), Some(&SpaceId::from("chat")))?;
    // A link that keeps nothing of a parent elsewhere leaves it unnamed.
    link(&tx, "work", "far", None);
    relinked(&tx, &SpaceId::from("work"), Some(&SpaceId::from("away")))?;

    assert_eq!(
        moves(&tx)?,
        [
            json!({"space_id": "work", "parent": {"id": "away", "name": "Plan the release"}}),
            json!({"space_id": "work", "parent": null}),
        ]
    );
    Ok(())
}

#[test]
fn moving_to_the_top_level_names_space_zero() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    link(&tx, "work", SpaceId::ROOT, None);

    relinked(&tx, &SpaceId::from("work"), Some(&SpaceId::from("chat")))?;

    assert_eq!(
        moves(&tx)?,
        [json!({"space_id": "work", "parent": {"id": SpaceId::ROOT, "name":"user"}})]
    );
    Ok(())
}

#[test]
fn a_link_that_stays_records_nothing() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;

    relinked(&tx, &SpaceId::from("work"), Some(&SpaceId::from("chat")))?;

    assert!(moves(&tx)?.is_empty());
    Ok(())
}

#[test]
fn a_space_below_a_built_in_space_tells_it_nothing() -> Result<()> {
    let mut db = fixture()?;
    let tx = write(&mut db)?;
    tx.execute(
        "INSERT INTO spaces(id,record) VALUES ('job','{\"name\":\"job\",\"created_at\":0}')",
        [],
    )?;
    crate::test_support::seeds::rows_recorded(&tx)?;
    link(&tx, "job", SpaceId::system().as_str(), None);

    created(&tx, &SpaceId::from("job"))?;
    leaving(&tx, &SpaceId::from("job"))?;

    let told: Vec<Value> = (journaled(&tx)?.into_iter())
        .filter(|event| event["space_id"] != "job")
        .collect();
    assert!(told.is_empty(), "{told:?}");
    Ok(())
}
