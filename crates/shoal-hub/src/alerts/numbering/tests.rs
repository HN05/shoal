use super::*;
use crate::stand_in::SuppliedRecords;
use shoal_daemon_base::alerts::{About, AlertKind, Kept, NewAlert};
use shoal_ids::space_ids::SpaceId;

/// A machine the hub numbers, with an unconfirmed alert 6 and the read
/// alerts `read`, each numbered and recorded at the time it pairs.
fn numbered(db: &mut rusqlite::Connection, read: &[(i64, UnixTime)]) -> AlertsReport {
    let tx = crate::test_support::write(db).unwrap();
    Kept::seeded(6, SpaceId::ROOT, "hi").seed(&tx);
    numbers_here::seed(&tx, 0, 0, &[]);
    numbers_here::await_confirmation(&tx, 6);
    for &(id, created_at) in read {
        let seen = Kept::seeded(id, SpaceId::ROOT, "seen").recorded_at(created_at);
        seen.marked_read().seed(&tx);
    }
    let reported = reported(&tx.state());
    tx.commit().unwrap();
    reported
}

fn ids(tx: &Write<'_>) -> Vec<i64> {
    alert_numbers(&tx.state())
}

/// Record an alert the store numbers, and withdraw it.
fn withdrawn(tx: &Write<'_>) {
    let alert = NewAlert::shoal(AlertKind::Message, About::default(), "hi".into());
    let id = shoal_daemon_base::alerts::insert(tx, None, &alert, false, false).unwrap();
    shoal_daemon_base::alerts::delete(tx, [id]);
}

#[test]
fn a_renumbered_alert_leaves_the_spares_below_its_number_to_later_ones() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let reported = numbered(&mut db, &[]);
    let answer = AlertNumbering {
        spares: vec![2, 3],
        renumbered: vec![AlertRenumbering { from: 6, to: 25 }],
        ..AlertNumbering::default()
    };
    let tx = crate::test_support::write(&mut db).unwrap();
    take(&tx, &SuppliedRecords, &reported, &answer, UnixTime::now()).unwrap();
    let next = shoal_daemon_base::alerts::numbering::next(&tx).unwrap();
    assert_eq!(next, Some(2));
    assert_eq!(reported_after(&tx).held, [25]);
}

fn reported_after(tx: &Write<'_>) -> AlertsReport {
    reported(&tx.state())
}

#[test]
fn a_number_given_again_displaces_the_read_alert_that_had_it_before() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let now = UnixTime::now();
    let long_ago = held_back::quiet_since(now) - std::time::Duration::from_secs(60);
    let reported = numbered(&mut db, &[(2, long_ago), (3, now), (4, long_ago)]);
    let answer = AlertNumbering {
        spares: vec![2, 3],
        confirmed: vec![6],
        ..AlertNumbering::default()
    };
    let tx = crate::test_support::write(&mut db).unwrap();
    take(&tx, &SuppliedRecords, &reported, &answer, now).unwrap();
    // The alert recorded since the quiet period began took 3 after the
    // hub gave it, so it stays, and 3 is no spare any longer.
    assert_eq!(ids(&tx), [3, 4, 6]);
    assert_eq!(reported_after(&tx).spares, [2]);
}

#[test]
fn a_spare_used_while_a_report_was_on_its_way_is_not_taken_again() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    numbers_here::seed(&tx, 0, 0, &[5, 6]);
    let reported = reported(&tx.state());
    // An alert takes 5 and is withdrawn before the hub's answer arrives,
    // which still names 5 as a spare.
    let used = shoal_daemon_base::alerts::numbering::next(&tx).unwrap();
    shoal_daemon_base::alerts::delete(&tx, [5]);
    let answer = AlertNumbering {
        spares: vec![5, 6, 7],
        ..AlertNumbering::default()
    };
    take(&tx, &SuppliedRecords, &reported, &answer, UnixTime::now()).unwrap();
    let next = shoal_daemon_base::alerts::numbering::next(&tx).unwrap();
    assert_eq!((used, next), (Some(5), Some(6)));
}

#[test]
fn a_number_taken_on_its_own_while_a_report_was_on_its_way_is_not_taken_again() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    numbers_here::seed(&tx, 20, 0, &[]);
    let reported = reported(&tx.state());
    // With no spare left, an alert takes 21 on its own and is withdrawn
    // before the hub's answer, which gives 21 as a spare.
    let used = shoal_daemon_base::alerts::numbering::next(&tx).unwrap();
    shoal_daemon_base::alerts::delete(&tx, [21]);
    let answer = AlertNumbering {
        spares: vec![21, 22],
        ..AlertNumbering::default()
    };
    take(&tx, &SuppliedRecords, &reported, &answer, UnixTime::now()).unwrap();
    let next = shoal_daemon_base::alerts::numbering::next(&tx).unwrap();
    assert_eq!((used, next), (Some(21), Some(22)));
}

#[test]
fn a_new_number_an_alert_here_took_meanwhile_waits_for_the_next_report() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let reported = numbered(&mut db, &[]);
    let tx = crate::test_support::write(&mut db).unwrap();
    // With no spare left, an alert takes 7 on its own and is withdrawn
    // before the hub's answer, which renumbers alert 6 to 7.
    let used = shoal_daemon_base::alerts::numbering::next(&tx).unwrap();
    let answer = AlertNumbering {
        renumbered: vec![AlertRenumbering { from: 6, to: 7 }],
        ..AlertNumbering::default()
    };
    take(&tx, &SuppliedRecords, &reported, &answer, UnixTime::now()).unwrap();
    assert_eq!(used, Some(7));
    assert_eq!(ids(&tx), [6]);
    assert_eq!(reported_after(&tx).unconfirmed, [6, 7]);
}

#[test]
fn a_number_the_store_gave_while_the_first_report_was_on_its_way_is_not_a_spare() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    let reported = reported(&tx.state());
    // Before the hub numbers this machine, an alert takes 1 from the store
    // and is withdrawn before the hub's first answer, which gives 1.
    withdrawn(&tx);
    let answer = AlertNumbering {
        spares: vec![1, 2],
        ..AlertNumbering::default()
    };
    take(&tx, &SuppliedRecords, &reported, &answer, UnixTime::now()).unwrap();
    let next = shoal_daemon_base::alerts::numbering::next(&tx).unwrap();
    assert_eq!(next, Some(2));
}

#[test]
fn numbering_on_its_own_after_a_first_answer_passes_every_number_the_store_gave() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    let reported = reported(&tx.state());
    // The store gives 1 to 3 while the first report is on its way, and
    // their alerts are withdrawn; the answer's spares are all among them.
    for _ in 0..3 {
        withdrawn(&tx);
    }
    let answer = AlertNumbering {
        spares: vec![1, 2, 3],
        ..AlertNumbering::default()
    };
    take(&tx, &SuppliedRecords, &reported, &answer, UnixTime::now()).unwrap();
    let next = shoal_daemon_base::alerts::numbering::next(&tx).unwrap();
    assert_eq!(next, Some(4));
}
