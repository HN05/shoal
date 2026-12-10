use std::collections::HashSet;
use std::path::Path;

use shoal_core::refusal::Reason;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{links::issue::Claim, test_support};
use shoal_store::Write;
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::{Claimant, check_claim, workers};
use crate::stand_in::StandInRecords;

const ISSUE: &str = "https://git.example.com/team/repo/issues/7";

fn issue() -> ItemRef {
    ISSUE.parse().unwrap()
}

/// A ready workspace `id` in repository `repo`, which assigns issue 7.
fn worker(db: &Write<'_>, id: &str) -> SpaceId {
    let workspace = seeds::ready_workspace(db, "repo", id, id).unwrap();
    assign(db, &workspace.id);
    workspace.id
}

/// A space `id` that assigns no issue.
fn bystander(db: &shoal_store::Write<'_>, id: &str) -> SpaceId {
    seeds::ready_workspace(db, "repo", id, id).unwrap().id
}

fn assign(db: &Write<'_>, id: &SpaceId) {
    crate::issue::details::link(db, id, ISSUE);
}

fn names(db: &Write<'_>, claimant: Claimant<'_>) -> Vec<String> {
    names_besides(db, &StandInRecords::default(), claimant)
}

fn names_besides(db: &Write<'_>, records: &StandInRecords, claimant: Claimant<'_>) -> Vec<String> {
    let found = workers(&db.read(), records, ISSUE, claimant, &HashSet::new()).unwrap();
    found
        .into_iter()
        .map(|worker| worker.id.to_string())
        .collect()
}

#[test]
fn another_space_refuses_a_sole_claim_and_names_its_number() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let other = worker(&db, "other");
    let claimant = bystander(&db, "claimant");

    let refused = check_claim(
        &db.read(),
        &StandInRecords::default(),
        &issue(),
        (Claimant::Space(&claimant), &HashSet::new()),
        Claim::Sole,
    );

    let error = refused.unwrap_err();
    assert_eq!(Reason::of(&error), Some(Reason::IssueWorked));
    let other_number: u32 = db
        .query_row("SELECT number FROM spaces WHERE id=?1", [&other], |row| {
            row.get(0)
        })
        .unwrap();
    let message = error.to_string();
    assert!(
        message.contains(&format!("space s{other_number} \"other\"")),
        "{message}"
    );
    assert!(!message.contains("claimant"), "{message}");
}

#[test]
fn a_shared_claim_returns_the_other_workers() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let other = worker(&db, "other");
    let claimant = bystander(&db, "claimant");

    let shared = check_claim(
        &db.read(),
        &StandInRecords::default(),
        &issue(),
        (Claimant::Space(&claimant), &HashSet::new()),
        Claim::Shared,
    )
    .unwrap();

    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].id, other);
}

#[test]
fn spaces_above_and_below_never_count() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let top = worker(&db, "top");
    let middle = bystander(&db, "middle");
    let below = worker(&db, "below");
    seeds::parent(&db, &middle, &top).unwrap();
    seeds::parent(&db, &below, &middle).unwrap();

    assert!(names(&db, Claimant::Space(&middle)).is_empty());
    // A new space below `middle` is a sibling of `below`.
    assert_eq!(names(&db, Claimant::Below(Some(&middle))), ["below"]);
}

#[test]
fn a_new_space_counts_its_siblings() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let parent = bystander(&db, "parent");
    let sibling = worker(&db, "sibling");
    seeds::parent(&db, &sibling, &parent).unwrap();

    assert_eq!(names(&db, Claimant::Below(Some(&parent))), ["sibling"]);
    assert_eq!(names(&db, Claimant::Below(None)), ["sibling"]);
}

#[test]
fn a_done_space_never_counts() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let finished = worker(&db, "finished");
    let records = StandInRecords {
        done: HashSet::from([finished]),
        ..StandInRecords::default()
    };

    assert!(names_besides(&db, &records, Claimant::Below(None)).is_empty());
}

#[test]
fn a_chat_counts_as_a_workspace_does() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let db = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let chat = test_support::chat("chat", None, "chat", Path::new("/"));
    seeds::chat(&db, &chat).unwrap();
    assign(&db, &chat.id);

    assert_eq!(names(&db, Claimant::Below(None)), ["chat"]);
}
