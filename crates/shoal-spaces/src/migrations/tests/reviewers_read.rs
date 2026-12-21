use anyhow::Result;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Key;
use shoal_store::kinds::{kept_moved, put_moved};
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::migrations::SCHEMA;

fn put_space(db: &rusqlite::Connection, id: &str, mode: &str, worktree: &str) -> Result<()> {
    let space = json!({"id": id, "name": id, "mode": mode, "created_at": 1, "worktree": worktree});
    let owner = SpaceId::from(id.to_owned());
    put_moved(db, "spaces", &Key::new(id), Some(&owner), &space)
}

fn put_access(db: &rusqlite::Connection, access: Value) -> Result<()> {
    let (space, worktree) = (access["space_id"].as_str(), access["worktree_id"].as_str());
    let (space, worktree) = (space.unwrap(), worktree.unwrap());
    let owner = SpaceId::from(space.to_owned());
    let key = Key::of(&[space, worktree]);
    put_moved(db, "worktree_accesses", &key, Some(&owner), &access)
}

#[test]
fn a_reviewer_reads_the_worktree_it_works_in_and_keeps_its_hold() -> Result<()> {
    let mut db = quiet_floor(&SCHEMA)?;
    migrate_to(&mut db, &SCHEMA, 47)?;
    put_space(&db, "reviewer", "review", "reviewed")?;
    put_space(&db, "worker", "worker", "work")?;
    let accesses = [
        json!({"space_id": "reviewer", "worktree_id": "reviewed", "access": "write",
            "hold": true}),
        json!({"space_id": "reviewer", "worktree_id": "work", "access": "read"}),
        json!({"space_id": "worker", "worktree_id": "work", "access": "write", "hold": true}),
    ];
    for access in &accesses {
        put_access(&db, access.clone())?;
    }

    migrate_to(&mut db, &SCHEMA, 48)?;

    let migrated: Vec<Value> = (kept_moved::<Value>(&db, "worktree_accesses")?)
        .into_iter()
        .map(|(_, access)| access)
        .collect();
    let read = json!({"space_id": "reviewer", "worktree_id": "reviewed", "access": "read",
        "hold": true});
    assert_eq!(migrated, [read, accesses[1].clone(), accesses[2].clone()]);
    Ok(())
}
