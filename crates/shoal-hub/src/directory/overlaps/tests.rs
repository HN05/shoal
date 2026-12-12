use std::collections::HashSet;

use serde_json::json;
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_protocol::hub::directory::Listed;
use shoal_store::test_support::migrated_with;

use super::{
    Overlap, RECIPIENTS, RETRY_AFTER, Telling, claim, delivered, deliveries, due_overlaps,
    record_delivered, record_told,
};
use crate::time::UnixTime;

const ISSUE: &str = "https://git.example.com/team/repo/issues/7";

/// Space `id` of `machine`, below `parent` when given, working `issues`.
fn listed(machine: &str, id: &str, parent: Option<&str>, issues: &[&str]) -> Listed {
    serde_json::from_value(json!({
        "machine": machine,
        "reported_at": 0,
        "id": id,
        "number": 1,
        "name": id,
        "status": "working",
        "parent": parent.unwrap_or(shoal_ids::space_ids::SpaceId::ROOT),
        "items": assigned(issues),
    }))
    .unwrap()
}

/// `issues` as a summary's items assigned to its space.
fn assigned(issues: &[&str]) -> Vec<serde_json::Value> {
    (issues.iter())
        .map(|url| json!({"url": url, "role": "assigned"}))
        .collect()
}

/// `listed` once its work is done.
fn done(mut listed: Listed) -> Listed {
    listed.space.space_state = Some(
        serde_json::from_value(json!({
            "presence": {"state": "ready"}, "agent": {"state": "none"}, "retention": [],
            "work": {
                "blocked": false,
                "done": {"head": "a".repeat(40), "cleanup": true, "integrated": false},
            },
        }))
        .unwrap(),
    );
    listed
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

/// The overlaps due at `now` for a report of `ids`.
fn due(
    db: &mut rusqlite::Connection,
    listed: &[Listed],
    ids: &[&str],
    now: UnixTime,
) -> Vec<Overlap> {
    let tx = crate::test_support::write(db).unwrap();
    let overlaps = due_overlaps(&tx, listed, &reported(ids), now).unwrap();
    tx.commit().unwrap();
    overlaps
}

fn found(db: &mut rusqlite::Connection, listed: &[Listed], ids: &[&str]) -> Vec<Overlap> {
    due(db, listed, ids, UnixTime::now())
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
fn a_pair_of_two_machines_is_due_once_until_its_delivery_is_late() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[ISSUE]),
    ];
    let start = UnixTime::now();

    let overlaps = due(&mut db, &spaces, &["a"], start);
    assert_eq!(pairs(&overlaps), [("a".into(), "b".into())]);
    // A report while its delivery runs, of either space, leaves it alone.
    assert!(due(&mut db, &spaces, &["a", "b"], start).is_empty());
    // A delivery that never finished is tried again by a later report.
    let late = start + RETRY_AFTER + std::time::Duration::from_secs(1);
    assert_eq!(due(&mut db, &spaces, &[], late).len(), 1);
}

#[test]
fn a_told_pair_is_never_due_again() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[ISSUE]),
    ];
    let overlaps = found(&mut db, &spaces, &["a"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    record_told(&tx, &overlaps[0]);
    tx.commit().unwrap();

    let late = UnixTime::now() + RETRY_AFTER * 2;
    assert!(due(&mut db, &spaces, &["a", "b"], late).is_empty());
}

#[test]
fn spaces_of_one_machine_are_left_to_that_machine() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("laptop", "b", None, &[ISSUE]),
    ];

    assert!(found(&mut db, &spaces, &["a", "b"]).is_empty());
}

#[test]
fn a_space_below_another_on_another_machine_never_overlaps() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        listed("laptop", "top", None, &[ISSUE]),
        listed("desktop", "middle", Some("top"), &[]),
        listed("server", "below", Some("middle"), &[ISSUE]),
    ];

    assert!(found(&mut db, &spaces, &["top", "below"]).is_empty());
}

#[test]
fn a_space_that_works_the_issue_no_more_never_overlaps() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        done(listed("desktop", "b", None, &[ISSUE])),
    ];

    assert!(found(&mut db, &spaces, &["a", "b"]).is_empty());
}

#[test]
fn each_side_takes_the_nearest_space_above_with_an_agent_as_its_coordinator() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    // Neither parent has an agent, so both sides share the lead's.
    let spaces = [
        with_agent("laptop", "lead", None),
        listed("laptop", "left", Some("lead"), &[]),
        listed("desktop", "right", Some("lead"), &[]),
        listed("laptop", "a", Some("left"), &[ISSUE]),
        listed("desktop", "b", Some("right"), &[ISSUE]),
    ];

    let overlaps = found(&mut db, &spaces, &["a"]);

    let lead = Some(SpaceId::from("lead".to_owned()));
    assert_eq!(overlaps[0].reported.coordinator, lead);
    assert_eq!(overlaps[0].other.coordinator, lead);
}

/// The recipients of `overlap`'s alerts.
fn recipients(overlap: &Overlap) -> Vec<String> {
    (deliveries(overlap, &[]).into_iter())
        .map(|delivery| delivery.recipient)
        .collect()
}

#[test]
fn a_shared_coordinator_is_one_recipient_of_the_pair() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        with_agent("laptop", "lead", None),
        listed("laptop", "a", Some("lead"), &[ISSUE]),
        listed("desktop", "b", Some("lead"), &[ISSUE]),
    ];

    let overlaps = found(&mut db, &spaces, &["a"]);

    assert_eq!(
        recipients(&overlaps[0]),
        ["space a", "space b", "coordinator lead"]
    );
}

#[test]
fn a_recipient_that_received_its_alert_is_left_out_of_a_retry() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[ISSUE]),
    ];
    let overlaps = found(&mut db, &spaces, &["a"]);
    let tx = crate::test_support::write(&mut db).unwrap();
    record_delivered(&tx, &overlaps[0], "space a");
    tx.commit().unwrap();

    let late = UnixTime::now() + RETRY_AFTER * 2;
    let retried = due(&mut db, &spaces, &[], late);

    let done = delivered(
        &crate::test_support::write(&mut db).unwrap().state(),
        &retried[0],
    );
    let outstanding: Vec<_> = (recipients(&retried[0]).into_iter())
        .filter(|recipient| !done.contains(recipient))
        .collect();
    assert_eq!(outstanding, ["space b", "user"]);
}

#[test]
fn a_retry_waits_out_a_delivery_to_every_recipient() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    // Each side has a coordinator of its own: the most recipients a pair has.
    let spaces = [
        with_agent("laptop", "left", None),
        with_agent("desktop", "right", None),
        listed("laptop", "a", Some("left"), &[ISSUE]),
        listed("desktop", "b", Some("right"), &[ISSUE]),
    ];

    let overlaps = found(&mut db, &spaces, &["a"]);

    let count = recipients(&overlaps[0]).len() as u32;
    assert_eq!(count, RECIPIENTS);
    assert!(RETRY_AFTER > crate::session::CALL_TIMEOUT * count);
}

#[test]
fn of_two_attempts_on_a_pair_only_one_claims_it() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[ISSUE]),
    ];
    let start = UnixTime::now();
    let first = due(&mut db, &spaces, &["a"], start).remove(0);
    // A report that came while the first attempt waited its turn retries it.
    let late = start + RETRY_AFTER + std::time::Duration::from_secs(1);
    let retry = due(&mut db, &spaces, &[], late).remove(0);

    let tx = crate::test_support::write(&mut db).unwrap();
    assert!(claim(&tx, &retry, late));
    assert!(!claim(&tx, &first, late));
    assert!(!claim(&tx, &retry, late));
}

/// The IDs of the deliveries of `overlap`'s alerts that the hub routes.
fn delivery_ids(overlap: &Overlap) -> Vec<DeliveryId> {
    (deliveries(overlap, &[]).into_iter())
        .filter_map(|delivery| match delivery.told {
            Telling::Routed(told) => Some(told.delivery),
            Telling::User { .. } => None,
        })
        .collect()
}

#[test]
fn a_retry_delivers_under_the_first_attempt_s_ids() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[ISSUE]),
    ];
    let start = UnixTime::now();
    let first = due(&mut db, &spaces, &["a"], start).remove(0);

    let late = start + RETRY_AFTER + std::time::Duration::from_secs(1);
    let retry = due(&mut db, &spaces, &[], late).remove(0);

    let ids = delivery_ids(&first);
    assert_eq!(delivery_ids(&retry), ids);
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn a_pair_found_again_once_the_hub_forgot_it_delivers_under_new_ids() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let spaces = [
        listed("laptop", "a", None, &[ISSUE]),
        listed("desktop", "b", None, &[ISSUE]),
    ];
    let start = UnixTime::now();
    let first = due(&mut db, &spaces, &["a"], start).remove(0);
    // Space b works the issue no more, so the retry forgets the pair.
    let late = start + RETRY_AFTER + std::time::Duration::from_secs(1);
    let apart = [spaces[0].clone(), listed("desktop", "b", None, &[])];
    assert!(due(&mut db, &apart, &[], late).is_empty());

    let again = due(&mut db, &spaces, &["b"], late).remove(0);

    assert!(
        (delivery_ids(&again).iter()).all(|id| !delivery_ids(&first).contains(id)),
        "{:?} reuses an ID of {:?}",
        delivery_ids(&again),
        delivery_ids(&first)
    );
}
