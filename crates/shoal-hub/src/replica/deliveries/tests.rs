use shoal_ids::member_ids::MemberId;
use shoal_protocol::subscriptions::{
    cursors::LogId,
    records::{Record, RecordKind, RepositoryItems},
};

use super::*;

fn cursor(sequence: i64) -> Cursor {
    Cursor {
        machine: Some(MemberId::from("laptop".to_owned())),
        log: LogId::generate(),
        sequence: Sequence::new(sequence),
    }
}

/// A repository record and the open items record of its repository, which
/// holds no state.
fn repository_and_items() -> [Member; 2] {
    let repository = shoal_protocol::test_support::repository("r1", "/checkouts".as_ref());
    let items = RepositoryItems {
        repository_id: repository.id.clone(),
        read_at: None,
        error: None,
    };
    [Record::Repository(repository), Record::OpenItems(items)].map(|record| Member {
        record,
        spaces: Vec::new(),
    })
}

#[test]
fn a_snapshot_delivers_only_state_records() {
    let Delivery::Snapshot { members, .. } = snapshot(cursor(4), repository_and_items().into())
    else {
        panic!("a snapshot delivers a snapshot");
    };
    let kinds: Vec<RecordKind> = (members.iter())
        .map(|member| member.record.key().kind)
        .collect();
    assert_eq!(kinds, [RecordKind::Repository]);
}

#[test]
fn a_batch_of_only_other_kinds_delivers_nothing() {
    let [repository, items] = repository_and_items();
    let changes = [Change::Put(Box::new(items.clone()))];
    assert!(batch(Sequence::new(3), cursor(4), &changes).is_none());
    let changes = [
        Change::Put(Box::new(items)),
        Change::Put(Box::new(repository)),
    ];
    let Some(Delivery::Batch { changes, .. }) = batch(Sequence::new(3), cursor(4), &changes) else {
        panic!("a batch with a state change delivers it");
    };
    assert_eq!(changes.len(), 1, "{changes:?}");
}
