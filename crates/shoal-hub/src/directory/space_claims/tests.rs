use rusqlite::Connection;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::hub::directory::Report;

use super::*;

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop"])
}

fn revision(revision: u64) -> Revision {
    Revision::new(revision)
}

fn ids(ids: &[&str]) -> HashSet<SpaceId> {
    ids.iter().map(|id| SpaceId::from(*id)).collect()
}

fn claimed(space: &str, claimed_in: u64) -> Claim {
    Claim {
        space: SpaceId::from(space),
        claimed_in: revision(claimed_in),
    }
}

#[test]
fn only_a_claim_taken_before_the_answer_the_machine_heard_is_abandoned() {
    let none = HashSet::new();
    let kept = Kept {
        heard: revision(10),
        present: &none,
        granted: &none,
    };
    let claims = vec![
        claimed("before", 9),
        claimed("same", 10),
        claimed("after", 11),
    ];
    assert_eq!(abandoned(claims, &kept), [SpaceId::from("before")]);
}

#[test]
fn a_claim_whose_removal_record_or_grant_the_machine_keeps_is_not_abandoned() {
    let (present, granted) = (ids(&["restorable"]), ids(&["granted"]));
    let kept = Kept {
        heard: revision(10),
        present: &present,
        granted: &granted,
    };
    let claims = vec![
        claimed("restorable", 1),
        claimed("granted", 1),
        claimed("gone", 1),
    ];
    assert_eq!(abandoned(claims, &kept), [SpaceId::from("gone")]);
}

/// Have laptop be granted the pooled space `a` and confirm it, numbered 4,
/// before or `after` the hub gives the answer it heard, and report its
/// spaces without it, as once it removed the space before any report
/// listed it.
fn removed_before_its_first_listing(db: &mut Connection, after: bool) {
    let (laptop, id) = (MemberId::from("laptop"), SpaceId::from("a"));
    let tx = crate::test_support::write(db).unwrap();
    crate::directory::claim_space(&tx, &laptop, &id).unwrap();
    let confirm =
        || crate::directory::keep_number_for_claim(&tx, &laptop, &id, SpaceNumber::new(4));
    if !after {
        confirm().unwrap();
    }
    let heard = next_revision(&tx).unwrap();
    if after {
        confirm().unwrap();
    }
    super::super::records::apply(&tx, &laptop, Report::Whole(Vec::new())).unwrap();
    let none = HashSet::new();
    let kept = Kept {
        heard,
        present: &none,
        granted: &none,
    };
    release_abandoned(&tx, &laptop, &kept).unwrap();
    tx.commit().unwrap();
}

/// Whether laptop claims the space `a`, and the spaces the hub keeps a
/// number for on laptop.
fn kept_for_laptop(db: &mut Connection) -> (bool, Vec<SpaceId>) {
    let (laptop, id) = (MemberId::from("laptop"), SpaceId::from("a"));
    let tx = crate::test_support::write(db).unwrap();
    let numbering = super::super::numbers::kept_for(&tx, &laptop, Revision::default()).unwrap();
    let renumbered = numbering.renumbered.into_iter().map(|kept| kept.space);
    (claimed_by(&tx.state(), &id, &laptop), renumbered.collect())
}

#[test]
fn a_report_releases_the_claim_and_number_of_a_space_removed_before_its_first_listing() {
    let mut db = database();
    removed_before_its_first_listing(&mut db, false);
    assert_eq!(kept_for_laptop(&mut db), (false, Vec::new()));
}

#[test]
fn a_report_keeps_the_claim_and_number_of_a_space_recorded_after_the_answer_it_heard() {
    let mut db = database();
    removed_before_its_first_listing(&mut db, true);
    assert_eq!(kept_for_laptop(&mut db), (true, vec![SpaceId::from("a")]));
}

#[test]
fn a_confirmation_leaves_the_claim_of_a_machine_the_space_moved_to() {
    let mut db = database();
    let (desk, laptop, id) = (
        MemberId::from("desk"),
        MemberId::from("laptop"),
        SpaceId::from("a"),
    );
    let tx = crate::test_support::write(&mut db).unwrap();
    crate::directory::claim_space(&tx, &laptop, &id).unwrap();
    claim(&tx, &desk, &id).unwrap();
    crate::directory::keep_number_for_claim(&tx, &laptop, &id, SpaceNumber::new(4)).unwrap();
    let claimers = (
        claimed_by(&tx.state(), &id, &desk),
        claimed_by(&tx.state(), &id, &laptop),
    );
    assert_eq!(claimers, (true, false));
}

#[test]
fn a_claimed_space_is_listed_as_claimed_until_its_machine_reports_it() {
    let mut db = database();
    let (laptop, id) = (MemberId::from("laptop"), SpaceId::from("a"));
    let tx = crate::test_support::write(&mut db).unwrap();
    crate::directory::claim_space(&tx, &laptop, &id).unwrap();
    crate::directory::keep_number_for_claim(&tx, &laptop, &id, SpaceNumber::new(4)).unwrap();
    let claimed: Vec<_> = (unlisted(&tx.state()).into_iter())
        .map(|claimed| (claimed.machine, claimed.space, claimed.number))
        .collect();
    assert_eq!(
        claimed,
        [(laptop.clone(), id.clone(), Some(SpaceNumber::new(4)))]
    );
    let fields = serde_json::json!({"name": "a", "status": "queued"});
    crate::test_support::record_listed_space(&tx, "laptop", ("a", 4), &fields).unwrap();
    assert!(unlisted(&tx.state()).is_empty());
}

#[test]
fn each_revision_is_later_than_those_before_it() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let revisions: Vec<_> = (0..3).map(|_| next_revision(&tx).unwrap()).collect();
    assert!(revisions.is_sorted_by(|a, b| a < b), "{revisions:?}");
}
