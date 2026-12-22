use shoal_ids::member_ids::MemberId;
use shoal_protocol::subscriptions::cursors::Cursor;

use super::*;

fn cursor(log: &LogId, sequence: i64) -> Cursor {
    Cursor {
        machine: Some(MemberId::from("m1")),
        log: log.clone(),
        sequence: Sequence::new(sequence),
    }
}

fn served(log: &LogId, expired_through: i64) -> Served {
    Served {
        log: log.clone(),
        expired_through: Sequence::new(expired_through),
    }
}

#[test]
fn a_cursor_of_the_peers_log_resumes_after_its_sequence() {
    let log = LogId::generate();

    let answered = answer(&CatchUp::After(cursor(&log, 7)), &served(&log, 3));

    assert_eq!(answered, Answer::After(Sequence::new(7)));
}

#[test]
fn a_cursor_at_the_expiry_point_resumes() {
    let log = LogId::generate();

    let answered = answer(&CatchUp::After(cursor(&log, 3)), &served(&log, 3));

    assert_eq!(answered, Answer::After(Sequence::new(3)));
}

#[test]
fn a_cursor_below_the_expiry_point_gets_a_snapshot() {
    let log = LogId::generate();

    let answered = answer(&CatchUp::After(cursor(&log, 2)), &served(&log, 3));

    assert_eq!(answered, Answer::Snapshot);
}

#[test]
fn a_cursor_of_another_log_gets_a_snapshot() {
    let (old, new) = (LogId::generate(), LogId::generate());

    let answered = answer(&CatchUp::After(cursor(&old, 9)), &served(&new, 0));

    assert_eq!(answered, Answer::Snapshot);
}

#[test]
fn a_snapshot_request_gets_a_snapshot() {
    let log = LogId::generate();

    let answered = answer(&CatchUp::Snapshot(None), &served(&log, 0));

    assert_eq!(answered, Answer::Snapshot);
}
