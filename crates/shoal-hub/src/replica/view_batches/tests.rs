use shoal_ids::member_ids::MemberId;
use shoal_protocol::subscriptions::{
    changes::{Change, Member},
    records::{Record, RepositoryItems},
};

use super::*;

fn laptop() -> Option<MemberId> {
    Some(MemberId::from("laptop".to_owned()))
}

fn cursor(log: &LogId, sequence: i64) -> Cursor {
    Cursor {
        machine: laptop(),
        log: log.clone(),
        sequence: Sequence::new(sequence),
    }
}

fn repository() -> Member {
    let repository = shoal_protocol::test_support::repository("r1", "/checkouts".as_ref());
    Member {
        record: Record::Repository(repository),
        spaces: Vec::new(),
    }
}

/// A batch numbered `sequence` that puts a state record, or only the open
/// items of a repository, which hold no state.
fn batch(sequence: i64, state: bool) -> Arc<Changes> {
    let member = match state {
        true => repository(),
        false => Member {
            record: Record::OpenItems(RepositoryItems {
                repository_id: "r1".into(),
                read_at: None,
                error: None,
            }),
            spaces: Vec::new(),
        },
    };
    Arc::new(Changes {
        machine: laptop(),
        sequence: Sequence::new(sequence),
        changes: vec![Change::Put(Box::new(member))],
    })
}

/// Batches that follow a snapshot at `log` 2.
fn following(log: &LogId) -> ViewBatches {
    let mut kept = ViewBatches::default();
    kept.forget();
    let forgotten = kept.want_snapshot();
    kept.snapshot_taken(forgotten, &cursor(log, 2));
    kept
}

/// Each batch's `after` and its cursor's number, or none for a snapshot.
fn resumed(resume: Resume) -> Option<Vec<(i64, i64)>> {
    let Resume::Batches(batches) = resume else {
        return None;
    };
    let numbers = batches.iter().map(|delivery| match delivery {
        Delivery::Batch { after, cursor, .. } => (after.get(), cursor.sequence.get()),
        Delivery::Snapshot { .. } => panic!("a resume delivers batches"),
    });
    Some(numbers.collect())
}

#[test]
fn a_copy_resumes_with_the_kept_batches_that_change_state_after_its_cursor() {
    let log = LogId::generate();
    let mut kept = following(&log);
    for (sequence, state) in [(2, true), (3, true), (4, false), (5, true)] {
        kept.received(&batch(sequence, state));
    }
    assert_eq!(
        resumed(kept.resume(Some(&cursor(&log, 3)))),
        Some(vec![(3, 5)])
    );
    assert_eq!(
        resumed(kept.resume(Some(&cursor(&log, 2)))),
        Some(vec![(2, 3), (3, 5)])
    );
}

#[test]
fn a_copy_of_another_log_none_or_one_older_than_the_kept_batches_takes_a_snapshot() {
    let log = LogId::generate();
    let kept = following(&log);
    for held in [
        None,
        Some(cursor(&LogId::generate(), 2)),
        Some(cursor(&log, 1)),
    ] {
        assert!(resumed(kept.resume(held.as_ref())).is_none(), "{held:?}");
    }
}

#[test]
fn dropping_the_oldest_kept_batch_leaves_a_copy_behind_it_short() {
    let log = LogId::generate();
    let mut kept = following(&log);
    for sequence in 3..=3 + KEPT_BATCHES as i64 {
        kept.received(&batch(sequence, true));
    }
    assert!(resumed(kept.resume(Some(&cursor(&log, 2)))).is_none());
    let resumed = resumed(kept.resume(Some(&cursor(&log, 3)))).unwrap();
    assert_eq!(resumed.len(), KEPT_BATCHES);
}

#[test]
fn a_snapshot_read_while_the_batches_were_forgotten_leaves_them_short() {
    let log = LogId::generate();
    let mut kept = ViewBatches::default();
    kept.forget();
    let forgotten = kept.want_snapshot();
    kept.forget();
    kept.snapshot_taken(forgotten, &cursor(&log, 2));
    assert!(resumed(kept.resume(Some(&cursor(&log, 2)))).is_none());
}

#[test]
fn batches_before_a_copy_wants_a_snapshot_are_not_kept() {
    let log = LogId::generate();
    let mut kept = ViewBatches::default();
    kept.forget();
    kept.received(&batch(1, true));
    assert_eq!(kept.kept().count(), 0);
    let forgotten = kept.want_snapshot();
    kept.received(&batch(2, true));
    kept.received(&batch(3, true));
    kept.snapshot_taken(forgotten, &cursor(&log, 2));
    assert_eq!(
        resumed(kept.resume(Some(&cursor(&log, 2)))),
        Some(vec![(2, 3)])
    );
}
