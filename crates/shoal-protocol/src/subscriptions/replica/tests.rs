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

fn local(space: &str) -> CopyKey {
    CopyKey::new(None, key(space))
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
    assert!(replica.get(&local("a")).is_none());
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
        replica.get(&CopyKey::new(Some(&other), key("x"))).is_some(),
        "another machine's record stays"
    );
    assert_eq!(replica.cursor(None), Some(Sequence::new(5)));
    assert_eq!(replica.cursor(Some(&other)), Some(Sequence::new(7)));
}

fn from(machine: &MemberId, sequence: i64, changes: Vec<Change>) -> Changes {
    Changes {
        machine: Some(machine.clone()),
        ..batch(sequence, changes)
    }
}

fn session_counts(replica: &Replica) -> Vec<(Option<String>, String, usize)> {
    (replica.copies())
        .map(|(key, member)| {
            let Record::Sessions(sessions) = &member.record else {
                unreachable!("only sessions are held");
            };
            let machine = key.machine.as_ref().map(ToString::to_string);
            (machine, key.record.id.clone(), sessions.sessions.len())
        })
        .collect()
}

#[test]
fn a_removal_drops_only_its_own_machines_copy() {
    let (one, two) = (
        MemberId::from("one".to_owned()),
        MemberId::from("two".to_owned()),
    );
    let mut replica = Replica::default();
    replica.apply(&from(&one, 1, vec![put(sessions("a", 1))]), &Every);
    replica.apply(&from(&two, 1, vec![put(sessions("a", 2))]), &Every);
    let removed = replica.apply(&from(&one, 2, vec![Change::Remove(key("a"))]), &Every);
    assert_eq!(keys(&removed), ["-a"]);
    assert_eq!(
        session_counts(&replica),
        [(Some("two".to_owned()), "a".to_owned(), 2)]
    );
}

#[test]
fn a_snapshot_keeps_another_machines_copy_of_the_same_record() {
    let (one, two) = (
        MemberId::from("one".to_owned()),
        MemberId::from("two".to_owned()),
    );
    let mut replica = Replica::default();
    replica.apply(&from(&one, 1, vec![put(sessions("a", 1))]), &Every);
    replica.apply(&from(&two, 1, vec![put(sessions("a", 2))]), &Every);
    let replaced = replica.replace(Some(&one), Sequence::new(4), [sessions("b", 1)], &Every);
    assert_eq!(keys(&replaced), ["-a", "b"]);
    assert_eq!(
        session_counts(&replica),
        [
            (Some("one".to_owned()), "b".to_owned(), 1),
            (Some("two".to_owned()), "a".to_owned(), 2),
        ]
    );
}

#[test]
fn a_resync_brings_each_machine_to_the_source_and_drops_one_it_lacks() {
    let (one, two) = (
        MemberId::from("one".to_owned()),
        MemberId::from("two".to_owned()),
    );
    let mut source = Replica::default();
    source.apply(&from(&one, 3, vec![put(sessions("a", 2))]), &Every);
    let mut behind = Replica::default();
    behind.apply(&from(&one, 1, vec![put(sessions("a", 1))]), &Every);
    behind.apply(&from(&two, 1, vec![put(sessions("a", 1))]), &Every);
    let resynced = behind.resync(&source, &Every);
    let by_machine: Vec<_> = (resynced.iter())
        .map(|changes| (changes.machine.clone(), keys(&changes.changes)))
        .collect();
    assert_eq!(
        by_machine,
        [
            (Some(one.clone()), vec!["a".to_owned()]),
            (Some(two.clone()), vec!["-a".to_owned()])
        ]
    );
    assert_eq!(
        session_counts(&behind),
        [(Some("one".to_owned()), "a".to_owned(), 2)]
    );
    assert_eq!(behind.cursor(Some(&one)), Some(Sequence::new(3)));
    assert_eq!(behind.cursor(Some(&two)), None);
}
