use shoal_ids::member_ids::MemberId;
use shoal_protocol::change_log::Sequence;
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
fn state_changes_leave_out_other_kinds() {
    let [repository, items] = repository_and_items();
    let changes = [
        Change::Put(Box::new(items)),
        Change::Put(Box::new(repository)),
    ];
    let kinds: Vec<RecordKind> = (state_changes(&changes).iter())
        .map(|change| change.key().kind)
        .collect();
    assert_eq!(kinds, [RecordKind::Repository]);
}
