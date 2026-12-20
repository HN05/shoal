//! The migration that moves the worktrees a removal record kept as held
//! into worktree removal records of their own.
use anyhow::Result;
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Key;
use shoal_store::kinds::{kept_moved, put_moved};
use shoal_store::test_support::schemas::{migrate_to, samples::quiet_floor};

use crate::migrations::SCHEMA;

fn checkpoint(worktree: &str, number: u64, expires_at: i64) -> Value {
    json!({"worktree_id": worktree, "repository_id": "repo", "number": number,
        "cause": "removal", "branch": "topic", "head": "a".repeat(40),
        "commit": "b".repeat(40), "files_omitted": false, "created_at": 1,
        "expires_at": expires_at})
}

#[test]
fn each_held_worktree_not_here_moves_into_a_record_of_its_own_with_a_free_number() -> Result<()> {
    let mut db = quiet_floor(&SCHEMA)?;
    migrate_to(&mut db, &SCHEMA, 43)?;
    let worktree = json!({"id": "here", "worktree_number": 1});
    put_moved(&db, "workspaces", &Key::new("here"), None, &worktree)?;
    let removed = json!({"worktree_id": "gone", "number": 2, "repository_id": "repo",
        "checkpoint": 1, "branch": "gone", "removed_at": 5, "expires_at": 100});
    put_moved(&db, "worktree_removals", &Key::new("gone"), None, &removed)?;
    let holder = json!({
        "space_id": "holder", "name": "holder", "cause": "manual", "removed_at": 54,
        "parent": {"id": "00000000-0000-0000-0000-000000000000", "name": "user"},
        "links": {"issues": [], "prs": [], "opened": [], "related": []},
        "held_worktrees": [
            {"checkpoint": checkpoint("held", 9, 218), "branch": "held",
                "base": {"commit": "c".repeat(40), "reference": "refs/heads/main"},
                "builds_on": 7, "setup_skipped": true, "access": "write"},
            {"checkpoint": checkpoint("read", 10, 219), "at": {"commit": "d".repeat(40)},
                "access": "read"},
            {"checkpoint": checkpoint("here", 11, 220), "branch": "here", "access": "write"},
        ],
    });
    let space = SpaceId::from("holder".to_owned());
    put_moved(
        &db,
        "removal_records",
        &Key::new("holder"),
        Some(&space),
        &holder,
    )?;

    migrate_to(&mut db, &SCHEMA, 44)?;

    let records: Vec<(String, Value)> = (kept_moved::<Value>(&db, "worktree_removals")?)
        .into_iter()
        .map(|(key, record)| (key.as_str().to_owned(), record))
        .collect();
    let held = json!({"worktree_id": "held", "number": 3, "repository_id": "repo",
        "checkpoint": 9, "branch": "held",
        "base": {"commit": "c".repeat(40), "reference": "refs/heads/main"},
        "builds_on": 7, "setup_skipped": true,
        "accesses": [{"space_id": "holder", "access": "write", "hold": true}],
        "removed_at": 54, "expires_at": 218});
    let read = json!({"worktree_id": "read", "number": 4, "repository_id": "repo",
        "checkpoint": 10, "at": {"commit": "d".repeat(40)},
        "accesses": [{"space_id": "holder", "access": "read", "hold": true}],
        "removed_at": 54, "expires_at": 219});
    assert_eq!(
        records,
        [
            ("gone".to_owned(), removed),
            ("held".to_owned(), held),
            ("read".to_owned(), read),
        ]
    );
    let [(_, holder)] = kept_moved::<Value>(&db, "removal_records")?
        .try_into()
        .unwrap();
    assert_eq!(holder["held_worktrees"], json!(["held", "read"]));
    Ok(())
}
