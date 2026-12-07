use serde_json::json;

use rusqlite::Connection;

use super::*;

fn database() -> Connection {
    crate::test_support::with_machines(&["desk", "laptop"])
}

fn alert(id: i64, message: &str) -> Alert {
    serde_json::from_value(json!({
        "id": id, "seq": id, "created_at": 0, "kind": "message", "sender": "user",
        "message": message, "read": false,
    }))
    .unwrap()
}

/// The records `db` holds.
fn state(db: &mut Connection) -> State {
    crate::test_support::write(db).unwrap().state()
}

/// What `member`'s report of `users` changed of the hub's copies.
fn report(db: &mut Connection, member: &str, users: UsersAlerts) -> Option<AlertCopies> {
    let tx = crate::test_support::write(db).unwrap();
    let changed = record(&tx, &MemberId::from(member.to_owned()), users).unwrap();
    tx.commit().unwrap();
    changed
}

#[test]
fn a_report_changes_only_the_copies_that_differ_and_names_their_machine() {
    let mut db = database();
    let whole = UsersAlerts::Whole(vec![alert(1, "one"), alert(2, "two")]);
    report(&mut db, "desk", whole);
    // A whole report replaces what the hub had: the alert it leaves out
    // goes, and one as it was changes nothing.
    let again = UsersAlerts::Whole(vec![alert(2, "two"), alert(3, "three")]);
    let Some(AlertCopies::Changed {
        changed, removed, ..
    }) = report(&mut db, "desk", again)
    else {
        panic!("no change");
    };
    let ids: Vec<i64> = changed.iter().map(|alert| alert.id).collect();
    assert_eq!((ids, removed), (vec![3], vec![1]));
    assert_eq!(changed[0].machine.as_ref().unwrap().name, "desk");
    let unchanged = UsersAlerts::Changes {
        changed: vec![alert(3, "three")],
        removed: Vec::new(),
    };
    assert_eq!(report(&mut db, "desk", unchanged), None);
}

#[test]
fn a_machine_reads_every_other_machine_s_copies_until_the_hub_forgets_them() {
    let mut db = database();
    report(&mut db, "desk", UsersAlerts::Whole(vec![alert(1, "desk")]));
    report(
        &mut db,
        "laptop",
        UsersAlerts::Whole(vec![alert(2, "laptop")]),
    );
    let laptop = MemberId::from("laptop".to_owned());
    let read = |db: &mut Connection| -> Vec<i64> {
        let others = others(&state(db), &laptop);
        others.iter().map(|alert| alert.id).collect()
    };
    assert_eq!(read(&mut db), [1]);
    let tx = crate::test_support::write(&mut db).unwrap();
    forget(&tx, &MemberId::from("desk".to_owned()));
    tx.commit().unwrap();
    assert!(read(&mut db).is_empty());
}

#[test]
fn what_another_machine_did_stays_until_the_alert_s_machine_reports_doing_it() {
    let mut db = database();
    let desk = MemberId::from("desk".to_owned());
    let unread = || vec![alert(1, "one"), alert(2, "two")];
    report(&mut db, "desk", UsersAlerts::Whole(unread()));
    let marks = AlertMarks {
        read: vec![MarkedAlert { id: 1, seq: 1 }],
        deleted: vec![MarkedAlert { id: 2, seq: 2 }],
    };
    let tx = crate::test_support::write(&mut db).unwrap();
    mark(&tx, &desk, &marks).unwrap();
    tx.commit().unwrap();
    // A report the desk sent before it heard undoes neither.
    assert_eq!(report(&mut db, "desk", UsersAlerts::Whole(unread())), None);
    assert_eq!(pending(&state(&mut db), &desk), marks);
    let laptop = MemberId::from("laptop".to_owned());
    let shown: Vec<(i64, bool)> = (others(&state(&mut db), &laptop).iter())
        .map(|alert| (alert.id, alert.read))
        .collect();
    assert_eq!(shown, [(1, true)]);
    let mut read = alert(1, "one");
    read.read = true;
    report(&mut db, "desk", UsersAlerts::Whole(vec![read]));
    assert_eq!(pending(&state(&mut db), &desk), AlertMarks::default());
}

#[test]
fn a_mark_of_an_alert_whose_number_another_took_since_changes_nothing() {
    let mut db = database();
    let desk = MemberId::from("desk".to_owned());
    // The desk's alert 1 is a newer one than the copy a machine marked.
    let mut newer = alert(1, "newer");
    newer.seq = 9;
    report(&mut db, "desk", UsersAlerts::Whole(vec![newer]));
    let stale = MarkedAlert { id: 1, seq: 1 };
    let marks = AlertMarks {
        read: vec![stale],
        deleted: vec![stale],
    };
    let tx = crate::test_support::write(&mut db).unwrap();
    assert_eq!(mark(&tx, &desk, &marks).unwrap(), None);
    tx.commit().unwrap();
    assert_eq!(pending(&state(&mut db), &desk), AlertMarks::default());
}

#[test]
fn a_whole_report_is_gone_of_the_kept_alerts_it_lacks_and_changes_of_those_they_remove() {
    let whole = UsersAlerts::Whole(vec![alert(1, "one"), alert(3, "three")]);
    let (alerts, gone) = reconciled(whole, vec![1, 2, 3]);
    let ids: Vec<_> = alerts.iter().map(|alert| alert.id).collect();
    assert_eq!((ids, gone), (vec![1, 3], vec![2]));
    let changes = UsersAlerts::Changes {
        changed: vec![alert(4, "four")],
        removed: vec![5],
    };
    let (alerts, gone) = reconciled(changes, Vec::new());
    let ids: Vec<_> = alerts.iter().map(|alert| alert.id).collect();
    assert_eq!((ids, gone), (vec![4], vec![5]));
}

/// Copies of alerts as the hub keeps them, plain and marked.
pub(super) fn copies() -> Vec<StoredCopy> {
    let copy = |id, release, read_marked, deleted| StoredCopy {
        member_id: "laptop".to_owned().into(),
        id,
        seq: id,
        alert: crate::kept_messages::kept_by(release, &json!({"name": "repo"})),
        read_marked,
        deleted,
    };
    vec![
        copy(1, Some("0.26.1"), false, false),
        copy(5, None, true, true),
    ]
}
