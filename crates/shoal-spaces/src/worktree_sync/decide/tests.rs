use super::*;

fn synced(content: i64, version: Version) -> Synced<i64> {
    Synced { content, version }
}

fn change(content: i64, based_on: Version) -> Change<i64> {
    Change { content, based_on }
}

#[test]
fn a_change_based_on_the_homes_version_applies() {
    let decision = ordered(&synced(1, 3), None, &change(2, 3));

    assert_eq!(decision, Ordered::Apply);
}

#[test]
fn a_change_based_on_an_older_version_is_set_aside() {
    let decision = ordered(&synced(1, 3), None, &change(2, 2));

    assert_eq!(decision, Ordered::SetAside);
}

#[test]
fn a_change_to_what_the_home_has_is_the_same() {
    let decision = ordered(&synced(2, 3), None, &change(2, 1));

    assert_eq!(decision, Ordered::Same);
}

#[test]
fn a_change_sent_again_after_a_lost_answer_counts_as_applied() {
    let taken = Taken {
        change: change(2, 1),
        version: 2,
    };

    let decision = ordered(&synced(5, 4), Some(&taken), &change(2, 1));

    assert_eq!(decision, Ordered::Taken(2));
}

#[test]
fn a_save_over_the_replicas_own_applied_change_applies() {
    let taken = Taken {
        change: change(2, 1),
        version: 4,
    };

    let decision = ordered(&synced(2, 4), Some(&taken), &change(3, 1));

    assert_eq!(decision, Ordered::Apply);
}

#[test]
fn a_save_over_a_change_someone_made_since_loses() {
    let taken = Taken {
        change: change(2, 1),
        version: 4,
    };

    let decision = ordered(&synced(9, 5), Some(&taken), &change(3, 1));

    assert_eq!(decision, Ordered::SetAside);
}

#[test]
fn a_round_applies_its_changes_as_one_change_set() {
    let current = |path: &str| match path {
        "a" => synced(1, 0),
        _ => synced(2, 4),
    };
    let changes = BTreeMap::from([
        ("a".to_owned(), change(10, 0)),
        ("b".to_owned(), change(20, 3)),
        ("c".to_owned(), change(30, 4)),
    ]);

    let received = received(4, current, &BTreeMap::new(), &changes);

    assert_eq!(received.seq, 5);
    let applied = BTreeMap::from([("a".to_owned(), 10), ("c".to_owned(), 30)]);
    assert_eq!(received.applied, applied);
    assert_eq!(received.outcomes["a"], Outcome::Applied(5));
    assert_eq!(received.outcomes["b"], Outcome::SetAside(synced(2, 4)));
}

#[test]
fn a_round_that_applies_nothing_keeps_the_sequence() {
    let changes = BTreeMap::from([("a".to_owned(), change(10, 0))]);

    let received = received(4, |_| synced(1, 2), &BTreeMap::new(), &changes);

    assert_eq!(received.seq, 4);
    assert!(received.applied.is_empty(), "{received:?}");
}

#[test]
fn updates_name_later_files_and_held_back_ones() {
    let versions = BTreeMap::from([
        ("a".to_owned(), 2),
        ("b".to_owned(), 5),
        ("c".to_owned(), 1),
    ]);
    let held_back = BTreeSet::from(["c".to_owned()]);

    let updates = updates(&versions, 3, &held_back);

    assert_eq!(updates, BTreeSet::from(["b".to_owned(), "c".to_owned()]));
}

#[test]
fn a_later_update_replaces_an_applied_outcome() {
    let outcome = Outcome::Applied(2);

    let taken = taking(Some(&7), Some(&outcome), Some(&synced(9, 4)));

    assert_eq!(taken, Some(Taking::Write(synced(9, 4))));
}

#[test]
fn a_set_aside_change_takes_the_homes_file() {
    let outcome = Outcome::SetAside(synced(9, 4));

    let taken = taking(Some(&7), Some(&outcome), None);

    assert_eq!(taken, Some(Taking::Write(synced(9, 4))));
}

#[test]
fn an_applied_change_is_recorded_whatever_the_replica_saved_since() {
    let outcome = Outcome::Applied(3);

    let taken = taking(Some(&7), Some(&outcome), Some(&synced(7, 3)));

    assert_eq!(taken, Some(Taking::Record(synced(7, 3))));
}

#[test]
fn an_update_alone_is_written() {
    assert_eq!(
        taking(None, None, Some(&synced(9, 4))),
        Some(Taking::Write(synced(9, 4)))
    );
    assert_eq!(taking::<i64>(None, None, None), None);
}

#[test]
fn only_what_the_replica_took_or_sent_gives_way_to_the_homes_file() {
    assert_eq!(replaceable(&1, None, None), [1]);
    assert_eq!(replaceable(&1, Some(&7), None), [1, 7]);
    assert_eq!(replaceable(&1, None, Some(&9)), [1, 9]);
}

#[test]
fn a_file_the_home_could_not_write_loses_and_leaves_the_sequence() {
    let current = |_: &str| synced(1, 2);
    let changes = BTreeMap::from([("a".to_owned(), change(10, 2))]);
    let received = received(4, current, &BTreeMap::new(), &changes);
    let unwritten = BTreeSet::from(["a".to_owned()]);

    let written = written(received, 4, &unwritten, current);

    assert_eq!(written.seq, 4);
    assert!(written.applied.is_empty());
    let outcomes = BTreeMap::from([("a".to_owned(), Outcome::SetAside(synced(1, 2)))]);
    assert_eq!(written.outcomes, outcomes);
}

#[test]
fn the_files_the_home_wrote_stay_one_change_set() {
    let current = |_: &str| synced(1, 2);
    let changes = BTreeMap::from([
        ("a".to_owned(), change(10, 2)),
        ("b".to_owned(), change(20, 2)),
    ]);
    let received = received(4, current, &BTreeMap::new(), &changes);
    let unwritten = BTreeSet::from(["a".to_owned()]);

    let written = written(received, 4, &unwritten, current);

    assert_eq!(written.seq, 5);
    assert_eq!(written.applied, BTreeMap::from([("b".to_owned(), 20)]));
    assert_eq!(written.outcomes["b"], Outcome::Applied(5));
}

#[test]
fn a_destination_lacks_files_it_held_back_from_before_the_target() {
    let held_back = BTreeSet::from(["a".to_owned(), "b".to_owned()]);
    let version_of = |path: &str| if path == "a" { 2 } else { 6 };

    let lacking = not_applied(&held_back, version_of, 5);

    assert_eq!(lacking, BTreeSet::from(["a".to_owned()]));
}

fn files(entries: &[(&str, i64)]) -> BTreeMap<String, i64> {
    (entries.iter())
        .map(|(file, content)| ((*file).to_owned(), *content))
        .collect()
}

#[test]
fn a_save_that_still_holds_what_went_aside_is_not_a_new_save() {
    let set_aside = files(&[("a", 1), ("b", 2), ("gone", 3)]);
    let changed = files(&[("a", 1), ("b", 5), ("c", 6)]);

    let (before, fresh) = set_aside_before(&set_aside, changed);

    assert_eq!(before, files(&[("a", 1)]));
    assert_eq!(fresh, files(&[("b", 5), ("c", 6)]));
}

#[test]
fn a_save_stays_set_aside_until_its_file_is_written() {
    let set_aside = files(&[("a", 1), ("b", 2)]);
    let lost = files(&[("c", 3), ("d", 4)]);
    let wrote = BTreeSet::from(["b".to_owned(), "d".to_owned()]);

    let still = still_set_aside(set_aside, &lost, &wrote);

    assert_eq!(still, files(&[("a", 1), ("c", 3)]));
}
