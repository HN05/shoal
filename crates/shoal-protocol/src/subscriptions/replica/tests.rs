use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::subscriptions::records::{Record, RecordKind, ReportedSessions};

fn sessions(space: &str, count: usize) -> Member {
    let session: crate::transcripts::ReportedSession = serde_json::from_value(
        serde_json::json!({"agent": "claude", "session": "s", "current": true}),
    )
    .unwrap();
    Member {
        record: Record::Sessions(ReportedSessions {
            space_id: SpaceId::from(space.to_owned()),
            sessions: vec![session; count],
        }),
        spaces: vec![SpaceId::from(space.to_owned())],
    }
}

fn key(space: &str) -> RecordKey {
    RecordKey {
        kind: RecordKind::Sessions,
        id: space.to_owned(),
    }
}

fn batch(sequence: i64, changes: Vec<Change>) -> Changes {
    Changes {
        machine: None,
        sequence: Sequence::new(sequence),
        changes,
    }
}

fn put(member: Member) -> Change {
    Change::Put(Box::new(member))
}

fn keys(changes: &[Change]) -> Vec<String> {
    (changes.iter())
        .map(|change| match change {
            Change::Put(member) => member.record.key().id,
            Change::Remove(key) => format!("-{}", key.id),
        })
        .collect()
}

struct Spaces(Vec<&'static str>);

impl Selection for Spaces {
    fn selects(&self, member: &Member) -> bool {
        (member.spaces.iter()).any(|space| self.0.contains(&space.as_str()))
    }
}

#[test]
fn applying_reports_only_what_changed_the_replica() {
    let mut replica = Replica::default();
    let first = replica.apply(
        &batch(1, vec![put(sessions("a", 1)), put(sessions("b", 1))]),
        &Every,
    );
    assert_eq!(keys(&first), ["a", "b"]);
    let again = vec![
        put(sessions("a", 1)),
        put(sessions("b", 2)),
        Change::Remove(key("c")),
    ];
    let second = replica.apply(&batch(2, again), &Every);
    assert_eq!(keys(&second), ["b"]);
    let removed = replica.apply(&batch(3, vec![Change::Remove(key("a"))]), &Every);
    assert_eq!(keys(&removed), ["-a"]);
    assert_eq!(replica.cursor(None), Some(Sequence::new(3)));
}

#[test]
fn a_record_leaving_the_selection_is_dropped() {
    let mut replica = Replica::default();
    let selection = Spaces(vec!["a"]);
    let held = replica.apply(
        &batch(1, vec![put(sessions("a", 1)), put(sessions("b", 1))]),
        &selection,
    );
    assert_eq!(keys(&held), ["a"]);
    let mut moved = sessions("a", 1);
    moved.spaces = vec![SpaceId::from("b".to_owned())];
    let dropped = replica.apply(&batch(2, vec![put(moved)]), &selection);
    assert_eq!(keys(&dropped), ["-a"]);
    assert!(replica.get(&key("a")).is_none());
}

#[test]
fn a_snapshot_replaces_only_its_machines_records_in_the_selection() {
    let mut replica = Replica::default();
    let other = MemberId::from("other".to_owned());
    let elsewhere = Changes {
        machine: Some(other.clone()),
        ..batch(7, vec![put(sessions("x", 1))])
    };
    replica.apply(&elsewhere, &Every);
    replica.apply(
        &batch(1, vec![put(sessions("a", 1)), put(sessions("b", 1))]),
        &Every,
    );
    let snapshot = [sessions("b", 2), sessions("c", 1)];
    let replaced = replica.replace(None, Sequence::new(5), snapshot, &Every);
    assert_eq!(keys(&replaced), ["-a", "b", "c"]);
    assert!(
        replica.get(&key("x")).is_some(),
        "another machine's record stays"
    );
    assert_eq!(replica.cursor(None), Some(Sequence::new(5)));
    assert_eq!(replica.cursor(Some(&other)), Some(Sequence::new(7)));
}
