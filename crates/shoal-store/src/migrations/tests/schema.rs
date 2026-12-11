//! What the schema's triggers and the writers' journal calls do: journal
//! spaces' events in the transaction that changes them, which removal
//! keeps.
use super::*;
use crate::test_support::{seeded, seeds};
use shoal_ids::space_ids::SpaceId;

#[test]
fn lifecycle_events_commit_and_roll_back_with_state() -> Result<()> {
    use shoal_protocol::events::SpaceEvent;
    let mut db = Connection::open_in_memory()?;
    migrate(&mut db)?;
    seeded(&mut db, |tx| seeds::repository(tx, &repository()))?;
    let created = |tx: &crate::Write<'_>| -> Result<()> {
        tx.execute_batch(
            "INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
                VALUES ('w','/work','worker','preparing','abc','/admin');
             INSERT INTO spaces(id,repository_id,record) VALUES ('w','repo','{\"name\":\"worker\",\"created_at\":0}');",
        )?;
        seeds::rows_recorded(tx)?;
        crate::journal::created(tx, &SpaceId::from("w"))
    };
    let w = SpaceId::from("w");
    let tx = crate::test_support::write(&mut db)?;
    created(&tx)?;
    crate::journal::append(&tx, &w, SpaceEvent::Ready)?;
    drop(tx);
    assert_eq!(journal_records(&db)?.len(), 0);

    seeded(&mut db, |tx| {
        created(tx)?;
        let failed = SpaceEvent::SetupFailed;
        crate::journal::append_caused(tx, &w, failed, None, Some("setup error"))?;
        crate::journal::append(tx, &w, SpaceEvent::Ready)
    })?;
    db.execute("DELETE FROM spaces WHERE id='w'", [])?;
    let records = journal_records(&db)?;
    let kinds: Vec<_> = records
        .iter()
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["created", "setup_failed", "ready"]);
    assert_eq!(records[1]["error"], "setup error");
    assert!(records.iter().all(|r| r["space_id"] == "w"
        && r["worktree"].is_object()
        && r["repository_id"] == "repo"));
    Ok(())
}

/// The journal's records, oldest first.
fn journal(db: &Connection) -> Result<Vec<shoal_protocol::events::EventDetails>> {
    (journal_records(db)?.into_iter())
        .map(|record| Ok(serde_json::from_value(record)?))
        .collect()
}

#[test]
fn renames_and_children_reach_their_spaces_logs() -> Result<()> {
    use shoal_protocol::events::{EventKind, SpaceEvent};
    let mut db = Connection::open_in_memory()?;
    migrate(&mut db)?;
    let tx = crate::test_support::write(&mut db)?;
    seeds::repository(&tx, &repository())?;
    let created = |id: &str, parent: Option<&str>, rows: &str| -> Result<()> {
        tx.execute_batch(rows)?;
        seeds::rows_recorded(&tx)?;
        if let Some(parent) = parent {
            let link = crate::parent_records::ParentLink {
                space_id: id.into(),
                parent_id: parent.into(),
                elsewhere: None,
            };
            crate::test_support::seeds::link(&tx, link);
        }
        crate::journal::created(&tx, &SpaceId::from(id))
    };
    created(
        "parent",
        None,
        "INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('parent','/plan','plan','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('parent','repo','{\"name\":\"plan\",\"created_at\":0}');",
    )?;
    created(
        "child",
        Some("parent"),
        "INSERT INTO workspaces(id,path,branch,state,base_commit,git_dir)
             VALUES ('child','/fix','fix','ready','abc','/admin');
         INSERT INTO spaces(id,repository_id,record)
             VALUES ('child','repo','{\"name\":\"fix\",\"created_at\":0}');",
    )?;
    created(
        "chat",
        Some("parent"),
        "INSERT INTO spaces(id,repository_id,record)
             VALUES ('chat','repo','{\"name\":\"helper\",\"mode\":\"chat\",\"created_at\":0}');",
    )?;
    tx.execute_batch(
        "UPDATE spaces SET record='{\"name\":\"Fix login\",\"created_at\":0}' WHERE id='child';
         UPDATE workspaces SET branch='fix/login' WHERE id='child';",
    )?;
    seeds::rows_recorded(&tx)?;
    crate::journal::append(&tx, &SpaceId::from("child"), SpaceEvent::Renamed)?;
    for id in ["chat", "child"] {
        crate::journal::leaving(&tx, &SpaceId::from(id))?;
        tx.execute("DELETE FROM spaces WHERE id=?1", [id])?;
    }
    tx.commit()?;
    let events: Vec<_> = journal(&db)?
        .into_iter()
        .filter(|event| !matches!(event.kind(), EventKind::Created | EventKind::Ready))
        .map(|event| {
            let space = event.space_id.to_string();
            let kind = event.kind();
            let detail = match &event.event {
                SpaceEvent::ChildCreated { child } | SpaceEvent::ChildRemoved { child } => {
                    Some(child.name.to_string())
                }
                SpaceEvent::Renamed => Some(format!(
                    "{} {}",
                    event.name,
                    event.branch().map(ToString::to_string).unwrap_or_default()
                )),
                _ => None,
            };
            (space, kind, detail)
        })
        .collect();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        events,
        [
            ("parent".into(), EventKind::ChildCreated, some("fix")),
            ("parent".into(), EventKind::ChildCreated, some("helper")),
            (
                "child".into(),
                EventKind::Renamed,
                some("Fix login fix/login")
            ),
            ("parent".into(), EventKind::ChildRemoved, some("helper")),
            ("parent".into(), EventKind::ChildRemoved, some("Fix login")),
        ]
    );
    Ok(())
}

#[test]
fn a_workspace_s_creation_takes_the_base_recorded_after_it() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    migrate(&mut db)?;
    seeded(&mut db, |tx| {
        seeds::repository(tx, &repository())?;
        tx.execute_batch(
            "INSERT INTO workspaces(id,path,branch,state,pending_plan)
                 VALUES ('w','/fix','fix','preparing','{}');
             INSERT INTO spaces(id,repository_id,record)
                 VALUES ('w','repo','{\"name\":\"fix\",\"created_at\":0}');",
        )?;
        seeds::rows_recorded(tx)?;
        crate::journal::created(tx, &SpaceId::from("w"))
    })?;
    crate::journal::amend_created_base(&db, &SpaceId::from("w"), "refs/heads/main")?;
    let created: Vec<_> = journal(&db)?
        .into_iter()
        .filter_map(|event| match event.event {
            shoal_protocol::events::SpaceEvent::Created { base_ref, .. } => Some(base_ref),
            _ => None,
        })
        .collect();
    assert_eq!(created, [Some("refs/heads/main".to_owned())]);
    Ok(())
}

/// The repository `repo` at `/repo`, which the spaces here are in.
fn repository() -> shoal_protocol::model::Repository {
    shoal_protocol::test_support::repository("repo", std::path::Path::new("/repo"))
}
