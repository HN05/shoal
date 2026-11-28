use super::*;
use crate::stand_in::StandInRecords;

/// A machine the hub numbers, with an unconfirmed alert 6 and the read
/// alerts `read`, each numbered and recorded at the time it pairs.
fn numbered(db: &mut rusqlite::Connection, read: &[(i64, UnixTime)]) -> AlertsReport {
    let tx = shoal_store::test_support::write(db).unwrap();
    tx.execute_batch(
        "INSERT INTO alerts(id,created_at,kind,sender,message) VALUES (6,0,'message','user','hi');
         INSERT INTO hub_alert_numbering(id,taken,seen) VALUES (1,0,0);
         INSERT INTO hub_unconfirmed_alerts(number) VALUES (6);",
    )
    .unwrap();
    for (id, at) in read {
        tx.execute(
            "INSERT INTO alerts(id,created_at,kind,sender,message,read)
                VALUES (?1,?2,'message','user','seen',1)",
            params![id, at],
        )
        .unwrap();
    }
    let reported = reported(&tx).unwrap();
    tx.commit().unwrap();
    reported
}

fn ids(db: &rusqlite::Connection) -> Vec<i64> {
    let mut statement = db.prepare("SELECT id FROM alerts ORDER BY id").unwrap();
    let ids = statement.query_map([], |row| row.get(0)).unwrap();
    ids.collect::<rusqlite::Result<_>>().unwrap()
}

#[test]
fn a_renumbered_alert_leaves_the_spares_below_its_number_to_later_ones() {
    let mut db = shoal_store::test_support::migrated().unwrap();
    let reported = numbered(&mut db, &[]);
    let answer = AlertNumbering {
        spares: vec![2, 3],
        renumbered: vec![AlertRenumbering { from: 6, to: 25 }],
        ..AlertNumbering::default()
    };
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    take(&tx, &StandInRecords, &reported, &answer, UnixTime::now()).unwrap();
    let next = shoal_daemon_base::alerts::numbering::next(&tx).unwrap();
    assert_eq!(next, Some(2));
    assert_eq!(reported_after(&tx).held, [25]);
}

fn reported_after(tx: &rusqlite::Connection) -> AlertsReport {
    reported(tx).unwrap()
}

#[test]
fn a_number_given_again_displaces_the_read_alert_that_had_it_before() {
    let mut db = shoal_store::test_support::migrated().unwrap();
    let now = UnixTime::now();
    let long_ago = held_back::quiet_since(now) - std::time::Duration::from_secs(60);
    let reported = numbered(&mut db, &[(2, long_ago), (3, now), (4, long_ago)]);
    let answer = AlertNumbering {
        spares: vec![2, 3],
        confirmed: vec![6],
        ..AlertNumbering::default()
    };
    let tx = shoal_store::test_support::write(&mut db).unwrap();
    take(&tx, &StandInRecords, &reported, &answer, now).unwrap();
    // The alert recorded since the quiet period began took 3 after the
    // hub gave it, so it stays, and 3 is no spare any longer.
    assert_eq!(ids(&tx), [3, 4, 6]);
    assert_eq!(reported_after(&tx).spares, [2]);
}
