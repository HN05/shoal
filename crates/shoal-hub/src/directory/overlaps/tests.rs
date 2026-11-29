use std::collections::HashSet;

use serde_json::json;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::Listed;
use shoal_store::test_support::migrated;

use super::record_new;

const ISSUE: &str = "https://git.example.com/team/repo/issues/7";

/// Space `id` of `machine`, below `parent` when given, working `issues`.
fn listed(machine: &str, id: &str, parent: Option<&str>, issues: &[&str]) -> Listed {
    serde_json::from_value(json!({
        "machine": machine, "reported_at": 0,
        "id": id, "number": 1, "name": id, "kind": "chat", "status": "working",
        "parent": parent, "issues": issues,
    }))
    .unwrap()
}

fn reported(ids: &[&str]) -> HashSet<SpaceId> {
    ids.iter()
        .map(|id| SpaceId::from((*id).to_owned()))
        .collect()
}

/// The pairs `record_new` finds, each as its two space IDs.
fn found(db: &mut rusqlite::Connection, listed: &[Listed], ids: &[&str]) -> Vec<(String, String)> {
    let tx = shoal_store::test_support::write(db).unwrap();
    let overlaps = record_new(&tx, listed, &reported(ids)).unwrap();
    tx.commit().unwrap();
    (overlaps.into_iter())
        .map(|overlap| {
            (
                overlap.reported.space.id.to_string(),
                overlap.other.space.id.to_string(),
            )
        })
        .collect()
}

#[test]
fn spaces_of_two_machines_on_one_issue_overlap_once() {
    let mut db = migrated().unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[ISSUE]),
    ];

    assert_eq!(found(&mut db, &spaces, &["a"]), [("a".into(), "b".into())]);
    // Neither the same report again nor the other machine's report of the
    // other space tells the pair again.
    assert!(found(&mut db, &spaces, &["a"]).is_empty());
    assert!(found(&mut db, &spaces, &["b"]).is_empty());
}

#[test]
fn spaces_of_one_machine_are_left_to_that_machine() {
    let mut db = migrated().unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("laptop", "b", None, &[ISSUE]),
    ];

    assert!(found(&mut db, &spaces, &["a", "b"]).is_empty());
}

#[test]
fn a_space_below_another_on_another_machine_never_overlaps() {
    let mut db = migrated().unwrap();
    let spaces = [
        listed("laptop", "top", None, &[ISSUE]),
        listed("desktop", "middle", Some("top"), &[]),
        listed("laptop", "below", Some("middle"), &[ISSUE]),
    ];

    assert!(found(&mut db, &spaces, &["top", "below"]).is_empty());
}

#[test]
fn a_space_that_works_the_issue_no_more_never_overlaps() {
    let mut db = migrated().unwrap();
    // A done space reports no issues.
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[]),
    ];

    assert!(found(&mut db, &spaces, &["a", "b"]).is_empty());
}
