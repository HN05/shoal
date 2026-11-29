use std::collections::HashSet;

use serde_json::json;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::Listed;
use shoal_store::test_support::migrated;

use super::{Overlap, new_overlaps, record_told};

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

/// [`listed`] for a space with an agent of its own.
fn with_agent(machine: &str, id: &str, parent: Option<&str>) -> Listed {
    let mut listed = listed(machine, id, parent, &[]);
    listed.space.agent = true;
    listed
}

fn reported(ids: &[&str]) -> HashSet<SpaceId> {
    (ids.iter())
        .map(|id| SpaceId::from((*id).to_owned()))
        .collect()
}

fn found(db: &rusqlite::Connection, listed: &[Listed], ids: &[&str]) -> Vec<Overlap> {
    new_overlaps(db, listed, &reported(ids)).unwrap()
}

fn pairs(overlaps: &[Overlap]) -> Vec<(String, String)> {
    (overlaps.iter())
        .map(|overlap| {
            let (a, b) = (
                &overlap.reported.listed.space.id,
                &overlap.other.listed.space.id,
            );
            (a.to_string(), b.to_string())
        })
        .collect()
}

#[test]
fn a_pair_of_two_machines_overlaps_until_it_is_told() {
    let mut db = migrated().unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[ISSUE]),
    ];

    let overlaps = found(&db, &spaces, &["a"]);
    assert_eq!(pairs(&overlaps), [("a".into(), "b".into())]);
    // Untold, as when a delivery failed, the next report finds it again.
    assert_eq!(found(&db, &spaces, &["a"]).len(), 1);
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    record_told(&tx, &overlaps[0]).unwrap();
    tx.commit().unwrap();
    assert!(found(&db, &spaces, &["a"]).is_empty());
    assert!(found(&db, &spaces, &["b"]).is_empty());
}

#[test]
fn spaces_of_one_machine_are_left_to_that_machine() {
    let db = migrated().unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("laptop", "b", None, &[ISSUE]),
    ];

    assert!(found(&db, &spaces, &["a", "b"]).is_empty());
}

#[test]
fn a_space_below_another_on_another_machine_never_overlaps() {
    let db = migrated().unwrap();
    let spaces = [
        listed("laptop", "top", None, &[ISSUE]),
        listed("desktop", "middle", Some("top"), &[]),
        listed("laptop", "below", Some("middle"), &[ISSUE]),
    ];

    assert!(found(&db, &spaces, &["top", "below"]).is_empty());
}

#[test]
fn a_space_that_works_the_issue_no_more_never_overlaps() {
    let db = migrated().unwrap();
    // A done space reports no issues.
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[]),
    ];

    assert!(found(&db, &spaces, &["a", "b"]).is_empty());
}

#[test]
fn each_side_takes_the_nearest_space_above_with_an_agent_as_its_coordinator() {
    let db = migrated().unwrap();
    // Neither parent has an agent, so both sides share the lead's.
    let spaces = [
        with_agent("laptop", "lead", None),
        listed("laptop", "left", Some("lead"), &[]),
        listed("desktop", "right", Some("lead"), &[]),
        listed("laptop", "a", Some("left"), &[ISSUE]),
        listed("desktop", "b", Some("right"), &[ISSUE]),
    ];

    let overlaps = found(&db, &spaces, &["a"]);

    let lead = Some(SpaceId::from("lead".to_owned()));
    assert_eq!(overlaps[0].reported.coordinator, lead);
    assert_eq!(overlaps[0].other.coordinator, lead);
}
