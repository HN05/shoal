use shoal_ids::member_ids::MemberId;
use shoal_protocol::{change_log::Sequence, subscriptions::cursors::LogId};

use super::*;

fn cursor(log: &LogId, sequence: i64) -> Cursor {
    Cursor {
        machine: Some(MemberId::from("m1")),
        log: log.clone(),
        sequence: Sequence::new(sequence),
    }
}

fn batch(log: &LogId, after: i64, through: i64) -> Delivery {
    Delivery::Batch {
        after: Sequence::new(after),
        cursor: cursor(log, through),
        changes: Vec::new(),
    }
}

fn snapshot(log: &LogId, sequence: i64) -> Delivery {
    Delivery::Snapshot {
        cursor: cursor(log, sequence),
        members: Vec::new(),
    }
}

#[test]
fn a_batch_after_the_held_cursor_applies() {
    let log = LogId::generate();

    let judged = judge(Some(&cursor(&log, 4)), &batch(&log, 4, 6));

    assert_eq!(judged, Judgement::Apply);
}

#[test]
fn a_batch_overlapping_the_held_cursor_applies() {
    let log = LogId::generate();

    let judged = judge(Some(&cursor(&log, 4)), &batch(&log, 2, 4));

    assert_eq!(judged, Judgement::Apply);
}

#[test]
fn a_batch_older_than_the_held_cursor_is_stale() {
    let log = LogId::generate();

    let judged = judge(Some(&cursor(&log, 4)), &batch(&log, 1, 3));

    assert_eq!(judged, Judgement::Stale);
}

#[test]
fn a_batch_after_a_gap_asks_again_from_the_held_cursor() {
    let log = LogId::generate();

    let judged = judge(Some(&cursor(&log, 4)), &batch(&log, 5, 6));

    assert_eq!(judged, Judgement::Resync(CatchUp::After(cursor(&log, 4))));
}

#[test]
fn a_batch_of_another_log_asks_for_a_snapshot() {
    let (old, new) = (LogId::generate(), LogId::generate());

    let judged = judge(Some(&cursor(&old, 4)), &batch(&new, 0, 1));

    let machine = Some(MemberId::from("m1"));
    assert_eq!(judged, Judgement::Resync(CatchUp::Snapshot(machine)));
}

#[test]
fn a_batch_without_a_held_cursor_asks_for_a_snapshot() {
    let log = LogId::generate();

    let judged = judge(None, &batch(&log, 0, 1));

    let machine = Some(MemberId::from("m1"));
    assert_eq!(judged, Judgement::Resync(CatchUp::Snapshot(machine)));
}

#[test]
fn a_snapshot_of_another_log_applies() {
    let (old, new) = (LogId::generate(), LogId::generate());

    let judged = judge(Some(&cursor(&old, 9)), &snapshot(&new, 1));

    assert_eq!(judged, Judgement::Apply);
}

#[test]
fn a_snapshot_older_than_the_held_cursor_is_stale() {
    let log = LogId::generate();

    let judged = judge(Some(&cursor(&log, 4)), &snapshot(&log, 3));

    assert_eq!(judged, Judgement::Stale);
}
