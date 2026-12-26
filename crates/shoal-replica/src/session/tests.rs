use shoal_ids::space_ids::SpaceId;
use shoal_protocol::subscriptions::{
    changes::{Change, Changes, Member},
    cursors::LogId,
    records::{Record, ReportedSessions},
    replica::CopyKey,
};

use super::*;

fn machine(name: &str) -> Option<MemberId> {
    Some(MemberId::from(name))
}

fn cursor(name: &str, log: &LogId, sequence: i64) -> Cursor {
    Cursor {
        machine: machine(name),
        log: log.clone(),
        sequence: Sequence::new(sequence),
    }
}

/// A record of the machine named `name`, standing for any state record.
fn record(name: &str) -> Member {
    let space = SpaceId::from(name.to_owned());
    Member {
        record: Record::Sessions(ReportedSessions {
            space_id: space.clone(),
            sessions: Vec::new(),
        }),
        spaces: vec![space],
    }
}

fn key(name: &str) -> CopyKey {
    CopyKey::new(machine(name).as_ref(), record(name).record.key())
}

fn snapshot(name: &str, log: &LogId, sequence: i64) -> Delivery {
    Delivery::Snapshot {
        cursor: cursor(name, log, sequence),
        members: vec![record(name)],
    }
}

fn batch(name: &str, log: &LogId, after: i64, through: i64, changes: Vec<Change>) -> Delivery {
    Delivery::Batch {
        after: Sequence::new(after),
        cursor: cursor(name, log, through),
        changes,
    }
}

fn listing(machines: &[(&str, Reach)]) -> BTreeMap<Option<MemberId>, Reach> {
    (machines.iter())
        .map(|(name, reach)| (machine(name), *reach))
        .collect()
}

/// The key of each record the batches put, and of each they remove after
/// a `-`, after the machine whose copy it is.
fn keys(batches: &[Changes]) -> Vec<String> {
    (batches.iter())
        .flat_map(|batch| {
            let machine = batch
                .machine
                .as_ref()
                .map_or("", |machine| machine.as_str());
            (batch.changes.iter()).map(move |change| match change {
                Change::Put(member) => format!("{machine}:{}", member.record.key().id),
                Change::Remove(key) => format!("{machine}:-{}", key.id),
            })
        })
        .collect()
}

fn unchanged(outcome: &Outcome) -> bool {
    outcome.changes.is_empty() && outcome.catch_up.is_empty()
}

fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

/// A session with an open link that holds `m1` through sequence 3 of `log`.
fn holding(log: &LogId, replica: &mut Replica) -> Session {
    let mut session = Session::default();
    let _ = session.opened();
    let _ = session.listed(listing(&[("m1", Reach::Online)]), replica);
    let _ = session.delivered(snapshot("m1", log, 3), replica);
    session
}

#[test]
fn a_machine_listed_while_the_link_is_open_is_asked_for_a_snapshot() {
    let mut session = Session::default();
    let _ = session.opened();

    let outcome = session.listed(listing(&[("m1", Reach::Online)]), &mut Replica::default());

    assert_eq!(outcome.catch_up, [CatchUp::Snapshot(machine("m1"))]);
}

#[test]
fn a_machine_listed_while_the_link_is_closed_is_asked_for_once_it_opens() {
    let mut session = Session::default();
    let listed = session.listed(listing(&[("m1", Reach::Online)]), &mut Replica::default());

    let asked = session.opened();

    assert_eq!(listed.catch_up, []);
    assert_eq!(asked, [CatchUp::Snapshot(machine("m1"))]);
}

#[test]
fn a_snapshot_holds_the_machines_records_and_its_state_kinds_cursor() {
    let (log, mut replica) = (LogId::generate(), Replica::default());

    let session = holding(&log, &mut replica);

    assert!(replica.get(&key("m1")).is_some());
    for kind in [RecordKind::Space, RecordKind::Thread] {
        let held = session.cursor(machine("m1").as_ref(), kind);
        assert_eq!(held, Some(&cursor("m1", &log, 3)), "{kind:?}");
    }
    let log_entries = session.cursor(machine("m1").as_ref(), RecordKind::LogEntry);
    assert_eq!(log_entries, None);
}

#[test]
fn a_reopened_link_resumes_from_the_held_cursor() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let mut session = holding(&log, &mut replica);
    session.lost(at(10));

    let asked = session.opened();

    assert_eq!(asked, [CatchUp::After(cursor("m1", &log, 3))]);
}

#[test]
fn a_batch_continuing_the_cursor_applies_and_moves_it() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let mut session = holding(&log, &mut replica);

    let removal = vec![Change::Remove(key("m1").record)];
    let outcome = session.delivered(batch("m1", &log, 3, 5, removal), &mut replica);

    assert_eq!(keys(&outcome.changes), ["m1:-m1"]);
    assert!(replica.get(&key("m1")).is_none());
    let held = session.cursor(machine("m1").as_ref(), RecordKind::Space);
    assert_eq!(held, Some(&cursor("m1", &log, 5)));
}

#[test]
fn a_gap_asks_again_from_the_cursor_once_until_an_answer_applies() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let mut session = holding(&log, &mut replica);

    let first = session.delivered(batch("m1", &log, 4, 5, Vec::new()), &mut replica);
    let second = session.delivered(batch("m1", &log, 5, 6, Vec::new()), &mut replica);

    assert_eq!(first.catch_up, [CatchUp::After(cursor("m1", &log, 3))]);
    assert!(unchanged(&second), "{second:?}");
    let held = session.cursor(machine("m1").as_ref(), RecordKind::Space);
    assert_eq!(held, Some(&cursor("m1", &log, 3)));
}

#[test]
fn a_batch_before_the_first_snapshot_asks_nothing_more() {
    let mut session = Session::default();
    let _ = session.opened();
    let _ = session.listed(listing(&[("m1", Reach::Online)]), &mut Replica::default());

    let log = LogId::generate();
    let delivery = batch("m1", &log, 0, 1, Vec::new());
    let outcome = session.delivered(delivery, &mut Replica::default());

    assert!(unchanged(&outcome), "{outcome:?}");
}

#[test]
fn a_delivery_while_the_link_is_closed_changes_nothing() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let mut session = holding(&log, &mut replica);
    session.lost(at(10));

    let delivery = batch("m1", &log, 3, 4, vec![Change::Remove(key("m1").record)]);
    let outcome = session.delivered(delivery, &mut replica);

    assert!(unchanged(&outcome), "{outcome:?}");
    assert!(replica.get(&key("m1")).is_some());
}

#[test]
fn an_unlisted_machine_loses_its_records_and_cursors() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let mut session = holding(&log, &mut replica);

    let outcome = session.listed(listing(&[]), &mut replica);

    assert_eq!(keys(&outcome.changes), ["m1:-m1"]);
    assert!(replica.get(&key("m1")).is_none());
    assert_eq!(
        session.cursor(machine("m1").as_ref(), RecordKind::Space),
        None
    );
    assert_eq!(session.freshness(machine("m1").as_ref()), None);
}

#[test]
fn a_delivery_of_an_unlisted_machine_changes_nothing() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let mut session = holding(&log, &mut replica);

    let outcome = session.delivered(snapshot("m2", &log, 4), &mut replica);

    assert!(unchanged(&outcome), "{outcome:?}");
    assert!(replica.get(&key("m2")).is_none());
}

#[test]
fn a_machine_caught_up_with_while_online_is_current() {
    let (log, mut replica) = (LogId::generate(), Replica::default());

    let session = holding(&log, &mut replica);

    let freshness = session.freshness(machine("m1").as_ref());
    assert_eq!(freshness, Some(Freshness::Current));
}

#[test]
fn a_lost_link_leaves_the_records_last_current_when_it_closed() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let mut session = holding(&log, &mut replica);
    session.lost(at(10));
    let _ = session.opened();
    let _ = session.listed(listing(&[("m1", Reach::Online)]), &mut replica);

    let reopened = session.freshness(machine("m1").as_ref());
    let delivery = batch("m1", &log, 3, 4, Vec::new());
    let _ = session.delivered(delivery, &mut replica);

    let stale = Freshness::Stale {
        last_current: at(10),
    };
    assert_eq!(reopened, Some(stale));
    let caught_up = session.freshness(machine("m1").as_ref());
    assert_eq!(caught_up, Some(Freshness::Current));
}

#[test]
fn an_away_machine_is_last_current_when_the_peer_last_reached_it() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let mut session = holding(&log, &mut replica);

    let away = Reach::Away { since: at(5) };
    let _ = session.listed(listing(&[("m1", away)]), &mut replica);
    session.lost(at(10));

    let freshness = session.freshness(machine("m1").as_ref());
    assert_eq!(
        freshness,
        Some(Freshness::Stale {
            last_current: at(5)
        })
    );
}

#[test]
fn a_restored_session_resumes_from_its_cursors_and_is_stale_until_it_catches_up() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let held: Vec<Held> = holding(&log, &mut replica).held(at(10)).collect();
    let stale = Some(Freshness::Stale {
        last_current: at(10),
    });

    let mut session = Session::restored(held);
    let stored = session.freshness(machine("m1").as_ref());
    let asked = session.opened();
    let _ = session.listed(listing(&[("m1", Reach::Online)]), &mut replica);
    let listed = session.freshness(machine("m1").as_ref());
    let _ = session.delivered(batch("m1", &log, 3, 3, Vec::new()), &mut replica);

    assert_eq!(asked, [CatchUp::After(cursor("m1", &log, 3))]);
    assert_eq!((stored, listed), (stale, stale));
    let caught_up = session.freshness(machine("m1").as_ref());
    assert_eq!(caught_up, Some(Freshness::Current));
}

#[test]
fn a_session_holds_only_the_machines_it_caught_up_with() {
    let (log, mut replica) = (LogId::generate(), Replica::default());
    let mut session = holding(&log, &mut replica);
    let away = Reach::Away { since: at(5) };
    let listed = listing(&[("m1", away), ("m2", Reach::Online)]);
    let _ = session.listed(listed, &mut replica);

    let held: Vec<Held> = session.held(at(10)).collect();

    let m1 = Held {
        machine: machine("m1"),
        cursor: Some(cursor("m1", &log, 3)),
        last_current: at(5),
    };
    assert_eq!(held, [m1]);
}

/// A session that starts after an update, of whose store only the outlines
/// and the times are left.
fn updated() -> Session {
    Session::restored([Held {
        machine: machine("m1"),
        cursor: None,
        last_current: at(5),
    }])
}

#[test]
fn a_machine_the_peer_cannot_read_stays_as_stale_as_it_was_until_its_snapshot_arrives() {
    let (log, mut replica, mut session) = (LogId::generate(), Replica::default(), updated());
    let asked = session.opened();
    let _ = session.listed(listing(&[("m1", Reach::Online)]), &mut replica);
    let complete = session.complete();

    session.unreadable(machine("m1").as_ref());

    assert_eq!(asked, [CatchUp::Snapshot(machine("m1"))]);
    assert_eq!((complete, session.complete()), (false, true));
    let stale = Freshness::Stale {
        last_current: at(5),
    };
    let freshness = session.freshness(machine("m1").as_ref());
    assert_eq!(freshness, Some(stale));
    assert_eq!(session.held(at(10)).next().unwrap().cursor, None);

    let taken = session.delivered(snapshot("m1", &log, 4), &mut replica);

    assert_eq!(taken.changes.len(), 1);
    let freshness = session.freshness(machine("m1").as_ref());
    assert_eq!(freshness, Some(Freshness::Current));
}

#[test]
fn an_answer_that_a_machine_is_unreadable_lets_the_session_ask_again() {
    let mut session = updated();
    let _ = session.opened();
    session.unreadable(machine("m1").as_ref());
    session.lost(at(10));

    assert_eq!(session.opened(), [CatchUp::Snapshot(machine("m1"))]);
}
