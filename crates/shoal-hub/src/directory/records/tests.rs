use rusqlite::Connection;
use serde_json::json;

use super::*;

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop"])
}

fn space(id: &str, name: &str) -> SpaceSummary {
    serde_json::from_value(json!({"id": id, "number": 1, "name": name, "parent": shoal_ids::space_ids::SpaceId::ROOT, "status": "working"}))
        .unwrap()
}

fn claim(tx: &Write<'_>, member: &MemberId, id: &SpaceId) -> Result<()> {
    super::super::space_claims::claim(tx, member, id)
}

fn report(db: &mut Connection, member: &str, report: Report) -> Vec<Conflict> {
    let tx = crate::test_support::write(db).unwrap();
    let (conflicts, _) = apply(&tx, &MemberId::from(member.to_owned()), report).unwrap();
    tx.commit().unwrap();
    conflicts
}

fn listed(db: &mut Connection) -> Vec<(String, String)> {
    let tx = crate::test_support::write(db).unwrap();
    let (spaces, _) = read(&tx.state());
    spaces
        .into_iter()
        .map(|listed| (listed.space.id.to_string(), listed.machine.to_string()))
        .collect()
}

#[test]
fn a_whole_report_replaces_what_the_machine_had() {
    let mut db = database();
    report(
        &mut db,
        "desk",
        Report::Whole(vec![space("a", "one"), space("b", "two")]),
    );
    report(&mut db, "desk", Report::Whole(vec![space("b", "two")]));
    assert_eq!(listed(&mut db), [("b".into(), "desk".into())]);
    let removed = vec![SpaceId::from("b".to_owned())];
    let changes = Report::Changes {
        changed: vec![space("c", "three")],
        removed,
    };
    report(&mut db, "desk", changes);
    assert_eq!(listed(&mut db), [("c".into(), "desk".into())]);
}

#[test]
fn a_second_machine_reporting_an_id_raises_one_conflict_and_is_left_out() {
    let mut db = database();
    report(&mut db, "desk", Report::Whole(vec![space("a", "one")]));
    let conflicts = report(&mut db, "laptop", Report::Whole(vec![space("a", "copy")]));
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].owner.as_str(), "desk");
    assert_eq!(conflicts[0].copy.as_str(), "laptop");
    let again = report(&mut db, "laptop", Report::Whole(vec![space("a", "copy")]));
    assert!(again.is_empty());
    assert_eq!(listed(&mut db), [("a".into(), "desk".into())]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let (_, kept) = read(&tx.state());
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].name.as_str(), "copy");
}

#[test]
fn the_earliest_copy_owns_an_id_its_owner_released() {
    let mut db = database();
    report(&mut db, "desk", Report::Whole(vec![space("a", "one")]));
    report(&mut db, "laptop", Report::Whole(vec![space("a", "moved")]));
    report(&mut db, "desk", Report::Whole(Vec::new()));
    assert_eq!(listed(&mut db), [("a".into(), "laptop".into())]);
    let tx = crate::test_support::write(&mut db).unwrap();
    assert!(read(&tx.state()).1.is_empty());
}

#[test]
fn a_forgotten_machine_hands_its_ids_to_their_copies() {
    let mut db = database();
    report(
        &mut db,
        "desk",
        Report::Whole(vec![space("a", "one"), space("b", "two")]),
    );
    report(&mut db, "laptop", Report::Whole(vec![space("a", "copy")]));
    let tx = crate::test_support::write(&mut db).unwrap();
    forget(&tx, &MemberId::from("desk".to_owned())).unwrap();
    tx.commit().unwrap();
    assert_eq!(listed(&mut db), [("a".into(), "laptop".into())]);
}

#[test]
fn a_claimed_space_changes_hands_without_a_conflict() {
    let mut db = database();
    report(&mut db, "desk", Report::Whole(vec![space("a", "moving")]));
    let tx = crate::test_support::write(&mut db).unwrap();
    claim(
        &tx,
        &MemberId::from("laptop".to_owned()),
        &"a".to_owned().into(),
    )
    .unwrap();
    tx.commit().unwrap();
    let conflicts = report(&mut db, "laptop", Report::Whole(vec![space("a", "moving")]));
    assert!(conflicts.is_empty());
    assert_eq!(listed(&mut db), [("a".into(), "laptop".into())]);
    let conflicts = report(&mut db, "desk", Report::Whole(vec![space("a", "moving")]));
    assert!(conflicts.is_empty());
    let tx = crate::test_support::write(&mut db).unwrap();
    assert!(read(&tx.state()).1.is_empty());
}

fn moved_to_laptop(db: &mut Connection) {
    report(db, "desk", Report::Whole(vec![space("a", "moving")]));
    let tx = crate::test_support::write(db).unwrap();
    claim(
        &tx,
        &MemberId::from("laptop".to_owned()),
        &"a".to_owned().into(),
    )
    .unwrap();
    tx.commit().unwrap();
    report(db, "laptop", Report::Whole(vec![space("a", "moving")]));
}

#[test]
fn a_moved_space_its_new_machine_ended_has_no_owner_before_the_old_one_ends_it() {
    let mut db = database();
    moved_to_laptop(&mut db);
    report(&mut db, "laptop", Report::Whole(Vec::new()));
    assert!(listed(&mut db).is_empty());
    report(&mut db, "desk", Report::Whole(vec![space("a", "ending")]));
    let tx = crate::test_support::write(&mut db).unwrap();
    let laptop = MemberId::from("laptop".to_owned());
    assert_eq!(
        owner_seen_by(&tx.state(), &"a".to_owned().into(), &laptop),
        None
    );
}

#[test]
fn a_moved_space_its_new_machine_restored_is_its_own() {
    let mut db = database();
    moved_to_laptop(&mut db);
    report(&mut db, "laptop", Report::Whole(Vec::new()));
    let conflicts = report(
        &mut db,
        "laptop",
        Report::Whole(vec![space("a", "restored")]),
    );
    assert!(conflicts.is_empty());
    report(&mut db, "desk", Report::Whole(Vec::new()));
    assert_eq!(listed(&mut db), [("a".into(), "laptop".into())]);
}

#[test]
fn a_machine_that_claims_a_space_sees_no_other_owner() {
    let mut db = database();
    report(&mut db, "desk", Report::Whole(vec![space("a", "moving")]));
    let (desk, laptop) = (
        MemberId::from("desk".to_owned()),
        MemberId::from("laptop".to_owned()),
    );
    let id = SpaceId::from("a".to_owned());
    let tx = crate::test_support::write(&mut db).unwrap();
    assert_eq!(owner_seen_by(&tx.state(), &id, &laptop), Some(desk.clone()));
    claim(&tx, &laptop, &id).unwrap();
    assert_eq!(owner_seen_by(&tx.state(), &id, &laptop), None);
    assert_eq!(owner_seen_by(&tx.state(), &id, &desk), Some(desk));
}

#[test]
fn a_claim_is_spent_when_its_space_ended_at_the_source_first() {
    let mut db = database();
    let (desk, laptop) = (
        MemberId::from("desk".to_owned()),
        MemberId::from("laptop".to_owned()),
    );
    let id = SpaceId::from("a".to_owned());
    report(&mut db, "desk", Report::Whole(vec![space("a", "moving")]));
    let tx = crate::test_support::write(&mut db).unwrap();
    claim(&tx, &laptop, &id).unwrap();
    tx.commit().unwrap();
    report(&mut db, "desk", Report::Whole(Vec::new()));
    report(&mut db, "laptop", Report::Whole(vec![space("a", "moving")]));
    report(&mut db, "laptop", Report::Whole(Vec::new()));
    report(&mut db, "desk", Report::Whole(vec![space("a", "back")]));
    let tx = crate::test_support::write(&mut db).unwrap();
    assert_eq!(owner_seen_by(&tx.state(), &id, &laptop), Some(desk));
}

#[test]
fn a_space_that_moves_back_before_its_copy_ends_conflicts_with_no_one() {
    let mut db = database();
    let (desk, laptop) = (
        MemberId::from("desk".to_owned()),
        MemberId::from("laptop".to_owned()),
    );
    let id = SpaceId::from("a".to_owned());
    let claim_by = |db: &mut Connection, member: &MemberId| {
        let tx = crate::test_support::write(db).unwrap();
        claim(&tx, member, &id).unwrap();
        tx.commit().unwrap();
    };
    report(&mut db, "desk", Report::Whole(vec![space("a", "moving")]));
    claim_by(&mut db, &laptop);
    report(&mut db, "laptop", Report::Whole(vec![space("a", "moving")]));
    claim_by(&mut db, &desk);
    report(&mut db, "desk", Report::Whole(vec![space("a", "back")]));
    assert_eq!(listed(&mut db), [("a".into(), "desk".into())]);
    let tx = crate::test_support::write(&mut db).unwrap();
    let (_, conflicts) = read(&tx.state());
    assert!(conflicts.iter().all(|conflict| conflict.copy != desk));
}

fn moving(id: &str, phase: shoal_protocol::transfer::MovePhase) -> SpaceSummary {
    use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};
    let snapshot = SpaceSnapshot {
        moving: Some(phase),
        ..SpaceSnapshot::chat()
    };
    SpaceSummary {
        space_state: Some(SpaceState::of(&snapshot)),
        ..space(id, "moving")
    }
}

#[test]
fn the_late_report_of_a_space_moved_away_lists_it_moved_away() {
    use shoal_protocol::transfer::MovePhase;
    let mut db = database();
    let (laptop, id) = (
        MemberId::from("laptop".to_owned()),
        SpaceId::from("a".to_owned()),
    );
    let tx = crate::test_support::write(&mut db).unwrap();
    claim(&tx, &laptop, &id).unwrap();
    tx.commit().unwrap();
    report(&mut db, "laptop", Report::Whole(vec![space("a", "moved")]));
    report(&mut db, "laptop", Report::Whole(Vec::new()));
    let moved_away = |db: &mut Connection| {
        let tx = crate::test_support::write(db).unwrap();
        listed_moved_away(&tx.state(), &id)
    };
    report(
        &mut db,
        "desk",
        Report::Whole(vec![moving("a", MovePhase::Delivering)]),
    );
    assert_eq!(listed(&mut db), [("a".into(), "desk".into())]);
    assert!(!moved_away(&mut db));
    report(
        &mut db,
        "desk",
        Report::Whole(vec![moving("a", MovePhase::Delivered)]),
    );
    assert!(moved_away(&mut db));
}

#[test]
fn a_revoked_machine_records_nothing() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let desk = MemberId::from("desk".to_owned());
    crate::members::revoke(&tx, &desk).unwrap();
    assert!(apply(&tx, &desk, Report::Whole(vec![space("a", "late")])).is_err());
    assert!(claim(&tx, &desk, &"b".to_owned().into()).is_err());
    drop(tx);
    assert!(listed(&mut db).is_empty());
}

#[test]
fn a_returning_machine_s_copy_of_a_space_taken_from_it_raises_no_conflict() {
    let mut db = database();
    report(&mut db, "desk", Report::Whole(vec![space("a", "taken")]));
    let tx = crate::test_support::write(&mut db).unwrap();
    let (laptop, desk, a) = (
        MemberId::from("laptop".to_owned()),
        MemberId::from("desk".to_owned()),
        SpaceId::from("a".to_owned()),
    );
    crate::packages::handovers::records::record_claimed(&tx, (&laptop, &a), &desk);
    tx.commit().unwrap();
    let conflicts = report(&mut db, "laptop", Report::Whole(vec![space("a", "taken")]));
    assert!(conflicts.is_empty());
    assert_eq!(listed(&mut db), [("a".into(), "desk".into())]);
}

fn kept_removed(db: &mut Connection) -> Vec<(String, String, Keeps)> {
    let tx = crate::test_support::write(db).unwrap();
    (kept(&tx.state()).into_iter())
        .map(|kept| (kept.space.to_string(), kept.machine.to_string(), kept.keeps))
        .collect()
}

fn report_kept(db: &mut Connection, member: &str, records: &[&str], files: &[&str]) {
    let ids = |ids: &[&str]| {
        ids.iter()
            .map(|id| SpaceId::from((*id).to_owned()))
            .collect()
    };
    let kept = KeptRemoved {
        restored: Vec::new(),
        completed: Vec::new(),
        records: ids(records),
        files: ids(files),
    };
    let tx = crate::test_support::write(db).unwrap();
    keep(&tx, &MemberId::from(member.to_owned()), &kept);
    tx.commit().unwrap();
}

#[test]
fn what_a_machine_keeps_of_removed_spaces_replaces_its_last_report_until_it_is_forgotten() {
    let mut db = database();
    report_kept(&mut db, "desk", &["a"], &["a", "b"]);
    report_kept(&mut db, "laptop", &["c"], &[]);
    report_kept(&mut db, "desk", &["b"], &["b"]);
    let expected = [
        ("b".into(), "desk".into(), Keeps::Files),
        ("b".into(), "desk".into(), Keeps::Record),
        ("c".into(), "laptop".into(), Keeps::Record),
    ];
    assert_eq!(kept_removed(&mut db), expected);
    let tx = crate::test_support::write(&mut db).unwrap();
    forget(&tx, &MemberId::from("laptop".to_owned())).unwrap();
    tx.commit().unwrap();
    assert_eq!(kept_removed(&mut db), expected[..2]);
}

#[test]
fn the_earliest_copy_is_the_one_reported_first_then_by_machine() {
    let copy = |member: &str, since: i64| {
        let member = MemberId::from(member.to_owned());
        (member, UnixTime::from_seconds(since), ())
    };
    let first = earliest(vec![copy("laptop", 5), copy("server", 3), copy("desk", 3)]);
    assert_eq!(first, Some(copy("desk", 3)));
    assert_eq!(earliest::<()>(Vec::new()), None);
}

#[test]
fn conflicts_come_by_since_when_their_copies_were_reported_then_by_space() {
    let copy = |since: i64, space: &str| {
        (
            UnixTime::from_seconds(since),
            SpaceId::from(space.to_owned()),
            (),
        )
    };
    let order = oldest_first(vec![copy(5, "a"), copy(3, "c"), copy(3, "b")]);
    assert_eq!(order, [copy(3, "b"), copy(3, "c"), copy(5, "a")]);
}

pub(super) fn kept_removed_samples() -> Vec<StoredKept> {
    let kept = |keeps| StoredKept {
        space_id: SpaceId::from("gone".to_owned()),
        member_id: MemberId::from("laptop".to_owned()),
        keeps,
    };
    vec![
        kept(Keeps::Record),
        kept(Keeps::Files),
        kept(Keeps::Completion),
        kept(Keeps::PendingRestore),
    ]
}

#[test]
fn completion_outlives_the_restore_record_until_the_space_returns() {
    let mut db = database();
    let id = SpaceId::generate();
    let mut report = KeptRemoved {
        completed: vec![id.clone()],
        records: vec![id.clone()],
        ..Default::default()
    };
    let update = |db: &mut Connection, report: &KeptRemoved| {
        let tx = crate::test_support::write(db).unwrap();
        keep(&tx, &MemberId::from("desk"), report);
        tx.commit().unwrap();
    };
    update(&mut db, &report);
    report.records.clear();
    update(&mut db, &report);
    assert_eq!(
        kept_removed(&mut db),
        [(id.to_string(), "desk".into(), Keeps::Completion)]
    );
    update(&mut db, &KeptRemoved::default());
    assert!(kept_removed(&mut db).is_empty());
}

#[test]
fn a_claim_invalidates_prior_completion_and_accepts_only_the_claimants_report() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let id = SpaceId::generate();
    let source = MemberId::from("desk".to_owned());
    let destination = MemberId::from("laptop".to_owned());
    let report = KeptRemoved {
        completed: vec![id.clone()],
        records: vec![id.clone()],
        ..Default::default()
    };
    keep(&tx, &source, &report);
    assert!(completed_removal(&tx.state(), &id));
    claim(&tx, &destination, &id).unwrap();
    assert!(!completed_removal(&tx.state(), &id));
    keep(&tx, &source, &report);
    assert!(!completed_removal(&tx.state(), &id));
    keep(&tx, &destination, &report);
    assert!(completed_removal(&tx.state(), &id));
    keep(&tx, &destination, &KeptRemoved::default());
    assert!(!completed_removal(&tx.state(), &id));
}

#[test]
fn a_delayed_completion_from_the_source_cannot_release_work_after_the_destination_ends() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("work".to_owned());
    let source = MemberId::from("desk".to_owned());
    let destination = MemberId::from("laptop".to_owned());
    let delayed = KeptRemoved {
        completed: vec![id.clone()],
        ..Default::default()
    };
    claim(&tx, &destination, &id).unwrap();
    let _ = apply(
        &tx,
        &destination,
        Report::Whole(vec![space("work", "restored")]),
    )
    .unwrap();
    let _ = apply(&tx, &destination, Report::Whole(Vec::new())).unwrap();
    assert!(super::super::space_claims::claimant(&tx.state(), &id).is_none());
    assert!(holder(&tx.state(), &id).is_none());
    keep(&tx, &source, &delayed);
    assert!(!completed_removal(&tx.state(), &id));
    claim(&tx, &source, &id).unwrap();
    keep(&tx, &source, &delayed);
    assert!(completed_removal(&tx.state(), &id));
}

#[test]
fn a_promoted_copy_can_report_completion_after_the_original_owner_leaves() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("work".to_owned());
    let original = MemberId::from("desk".to_owned());
    let copy = MemberId::from("laptop".to_owned());
    claim(&tx, &original, &id).unwrap();
    for member in [&original, &copy] {
        let _ = apply(&tx, member, Report::Whole(vec![space("work", "copy")])).unwrap();
    }
    let _ = apply(&tx, &original, Report::Whole(Vec::new())).unwrap();
    assert_eq!(holder(&tx.state(), &id).as_ref(), Some(&copy));
    let _ = apply(&tx, &copy, Report::Whole(Vec::new())).unwrap();
    let report = KeptRemoved {
        completed: vec![id.clone()],
        ..Default::default()
    };
    keep(&tx, &original, &report);
    assert!(!completed_removal(&tx.state(), &id));
    keep(&tx, &copy, &report);
    assert!(completed_removal(&tx.state(), &id));
}

#[test]
fn a_restored_listing_after_reconnection_supersedes_a_previous_claimant() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("work".to_owned());
    let importer = MemberId::from("desk".to_owned());
    let source = MemberId::from("laptop".to_owned());
    let report = KeptRemoved {
        completed: vec![id.clone()],
        ..Default::default()
    };
    claim(&tx, &importer, &id).unwrap();
    for member in [&importer, &source] {
        let _ = apply(&tx, member, Report::Whole(vec![space("work", "restored")])).unwrap();
        let _ = apply(&tx, member, Report::Whole(Vec::new())).unwrap();
        keep(&tx, &importer, &report);
        assert_eq!(completed_removal(&tx.state(), &id), member == &importer);
    }
    keep(&tx, &source, &report);
    assert!(completed_removal(&tx.state(), &id));
}

#[test]
fn a_restore_removed_offline_supersedes_the_importers_completion_on_reconnection() {
    let mut db = database();
    let tx = crate::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("work");
    let importer = MemberId::from("desk");
    let source = MemberId::from("laptop");
    let completed = KeptRemoved {
        completed: vec![id.clone()],
        ..Default::default()
    };
    let mut restored = KeptRemoved {
        restored: vec![id.clone()],
        ..Default::default()
    };
    claim(&tx, &importer, &id).unwrap();
    keep(&tx, &importer, &completed);
    assert_eq!(keep(&tx, &source, &restored), Vec::<SpaceId>::new());
    assert!(!completed_removal(&tx.state(), &id));
    let _ = apply(&tx, &importer, Report::Whole(vec![space("work", "import")])).unwrap();
    let other = SpaceId::from("other");
    restored.restored.push(other.clone());
    assert_eq!(keep(&tx, &source, &restored), [other]);
    restored.restored.pop();
    let _ = apply(&tx, &importer, Report::Whole(Vec::new())).unwrap();
    keep(&tx, &importer, &completed);
    assert!(!completed_removal(&tx.state(), &id));
    assert_eq!(kept(&tx.state()), Vec::new());
    assert_eq!(keep(&tx, &source, &restored), restored.restored);
    assert!(!completed_removal(&tx.state(), &id));
    keep(&tx, &importer, &completed);
    assert!(!completed_removal(&tx.state(), &id));
    restored.completed.push(id.clone());
    keep(&tx, &source, &restored);
    assert!(completed_removal(&tx.state(), &id));
}
