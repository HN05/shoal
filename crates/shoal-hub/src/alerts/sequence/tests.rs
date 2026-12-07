use std::time::Duration;

use rusqlite::Connection;

use super::*;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// What a machine reports of its alert numbers.
#[derive(Default)]
struct Report<'a> {
    left: &'a [i64],
    unconfirmed: &'a [i64],
    held: &'a [i64],
}

/// `member`'s `report` as of `now`, and the numbering the hub answers it
/// with.
fn report(db: &mut Connection, member: &str, report: Report<'_>, now: UnixTime) -> AlertNumbering {
    let tx = crate::test_support::write(db).unwrap();
    let report = AlertsReport {
        spares: report.left.to_vec(),
        unconfirmed: report.unconfirmed.to_vec(),
        held: report.held.to_vec(),
        users: None,
    };
    let numbering = number(&tx, &MemberId::from(member.to_owned()), &report, now).unwrap();
    tx.commit().unwrap();
    numbering
}

/// Hold `number` back for a quiet period from `now`, as once a machine
/// freed it.
fn held_back(db: &mut Connection, number: i64, now: UnixTime) {
    let tx = crate::test_support::write(db).unwrap();
    free(&tx, number, now);
    tx.commit().unwrap();
}

fn renumbering(from: i64, to: i64) -> AlertRenumbering {
    AlertRenumbering { from, to }
}

fn numbers(range: impl IntoIterator<Item = i64>) -> Vec<i64> {
    range.into_iter().collect()
}

#[test]
fn the_first_machine_keeps_its_numbers_and_the_next_takes_the_smallest_free() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let now = UnixTime::now();
    let unconfirmed = &[1, 2, 5];
    let desk = report(
        &mut db,
        "desk",
        Report {
            unconfirmed,
            ..Report::default()
        },
        now,
    );
    assert_eq!(desk.confirmed, [1, 2, 5]);
    assert_eq!(desk.spares, [numbers([3, 4]), numbers(6..24)].concat());
    // A machine joining with alerts of its own renumbers each that
    // another machine holds.
    let unconfirmed = &[3, 40];
    let laptop = report(
        &mut db,
        "laptop",
        Report {
            unconfirmed,
            ..Report::default()
        },
        now,
    );
    assert_eq!(laptop.renumbered, [renumbering(3, 24)]);
    assert_eq!(laptop.confirmed, [40]);
    assert_eq!(laptop.spares, [numbers(25..40), numbers(41..46)].concat());
}

#[test]
fn a_read_alert_s_number_is_given_again_only_after_its_quiet_period() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let now = UnixTime::now();
    let desk = report(&mut db, "desk", Report::default(), now);
    assert_eq!(desk.spares, numbers(1..21));
    // An unread alert holds the spare it took, and a read one frees it.
    let left = &desk.spares[1..];
    let held = report(
        &mut db,
        "desk",
        Report {
            left,
            held: &[1],
            ..Report::default()
        },
        now,
    );
    assert_eq!(held.spares, [numbers(2..21), numbers([21])].concat());
    let left = &held.spares;
    report(
        &mut db,
        "desk",
        Report {
            left,
            ..Report::default()
        },
        now,
    );
    let laptop = report(&mut db, "laptop", Report::default(), now + DAY * 6);
    assert_eq!(laptop.spares, numbers(22..42));
    let phone = report(&mut db, "phone", Report::default(), now + DAY * 8);
    assert_eq!(phone.spares[0], 1);
}

#[test]
fn a_number_a_machine_took_on_its_own_takes_another_while_held_back() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let now = UnixTime::now();
    held_back(&mut db, 7, now);
    let unconfirmed = &[7];
    let desk = report(
        &mut db,
        "desk",
        Report {
            unconfirmed,
            ..Report::default()
        },
        now,
    );
    assert_eq!(desk.renumbered, [renumbering(7, 1)]);
}

#[test]
fn an_unread_alert_keeps_its_number_unless_another_machine_holds_it() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let now = UnixTime::now();
    let desk = report(&mut db, "desk", Report::default(), now);
    // The laptop's alert holds 3, a number the hub lost track of and
    // holds back, and 5, a spare of the desk's.
    held_back(&mut db, 30, now);
    let held = &[30, desk.spares[4]];
    let laptop = report(
        &mut db,
        "laptop",
        Report {
            held,
            ..Report::default()
        },
        now,
    );
    assert_eq!(laptop.renumbered, [renumbering(5, 21)]);
    let phone = report(&mut db, "phone", Report::default(), now);
    assert!(!phone.spares.contains(&30), "{:?}", phone.spares);
}

#[test]
fn spares_a_machine_used_or_never_heard_of_wait_out_their_quiet_period() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let now = UnixTime::now();
    let first = report(&mut db, "desk", Report::default(), now);
    let used = &first.spares[..5];
    let left = &first.spares[5..];
    let second = report(
        &mut db,
        "desk",
        Report {
            left,
            ..Report::default()
        },
        now,
    );
    assert!(
        second.spares.iter().all(|spare| !used.contains(spare)),
        "{:?} {used:?}",
        second.spares
    );
    assert_eq!(second.spares.len(), SPARES);
    let laptop = report(&mut db, "laptop", Report::default(), now);
    assert!(laptop.spares.iter().all(|spare| *spare > 25));
}

#[test]
fn a_revoked_machine_s_numbers_wait_out_their_quiet_period() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let now = UnixTime::now();
    report(&mut db, "desk", Report::default(), now);
    let tx = crate::test_support::write(&mut db).unwrap();
    forget(&tx, &MemberId::from("desk".to_owned()), now);
    tx.commit().unwrap();
    let laptop = report(&mut db, "laptop", Report::default(), now + DAY);
    assert_eq!(laptop.spares, numbers(21..41));
}

pub(super) fn kept_numbers() -> Vec<KeptAlertNumber> {
    let kept = |number, spare| KeptAlertNumber {
        number,
        member_id: "laptop".to_owned().into(),
        spare,
    };
    vec![kept(1, false), kept(2, true)]
}

pub(super) fn freed_numbers() -> Vec<FreedAlertNumber> {
    vec![FreedAlertNumber {
        number: 3,
        freed_at: UnixTime::from_seconds(1_700_000_000),
    }]
}
