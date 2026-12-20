use futures_util::FutureExt as _;
use serde_json::{Value, json};

use super::{
    ClientInfo, ClientKind, Update,
    events::{Event, OwnerChange, SessionEvent},
    model::{Identity, Origin, origin},
    sequence::{Next, Sequence, Stale},
    updates::{self, MAX_QUEUED_UPDATES},
    wire,
};
use crate::{BlockId, ClientId, Error, SessionId};

fn session_event(name: &str, payload: Value) -> Value {
    json!({
        "type": "session_event",
        "payload": {"session_id": "session:1", "event": {"type": name, "payload": payload}},
    })
}

fn closed(block: &str) -> Value {
    session_event("block_closed", json!({"block_id": block}))
}

#[test]
fn events_the_snapshot_includes_are_skipped() {
    let mut sequence = Sequence::default();
    sequence.snapshot_at(2);
    assert_eq!(sequence.next(1, closed("block:1")), Next::Skip);
    assert_eq!(sequence.next(2, closed("block:2")), Next::Skip);
    assert_eq!(
        sequence.next(3, closed("block:3")),
        Next::Forward(Event::Session {
            session: SessionId::new("session:1"),
            event: SessionEvent::BlockClosed {
                block: BlockId::new("block:3"),
            },
        })
    );
}

#[test]
fn a_gap_or_a_dropped_event_asks_for_a_fresh_snapshot() {
    let mut sequence = Sequence::default();
    assert!(matches!(
        sequence.next(1, closed("block:1")),
        Next::Forward(_)
    ));
    assert_eq!(
        sequence.next(3, closed("block:3")),
        Next::Refresh(Stale::Gap {
            expected: 2,
            received: 3,
        })
    );
    let mut sequence = Sequence::default();
    let dropped = json!({"type": "event_dropped", "payload": {}});
    assert_eq!(sequence.next(1, dropped), Next::Refresh(Stale::Dropped));
}

#[test]
fn ownership_and_session_events_decode_with_their_fields() {
    let mut sequence = Sequence::default();
    let changed = session_event(
        "block_owner_changed",
        json!({"block_id": "block:1", "owner": "client:2", "previous": "client:1", "reason": "take"}),
    );
    assert_eq!(
        sequence.next(1, changed),
        Next::Forward(Event::Session {
            session: SessionId::new("session:1"),
            event: SessionEvent::BlockOwnerChanged {
                block: BlockId::new("block:1"),
                owner: Some(ClientId::new("client:2")),
                previous: Some(ClientId::new("client:1")),
                reason: OwnerChange::Take,
            },
        })
    );
    let destroyed = session_event("session_destroyed", json!({}));
    assert_eq!(
        sequence.next(2, destroyed),
        Next::Forward(Event::SessionDestroyed {
            session: SessionId::new("session:1"),
        })
    );
    let moved = json!({"type": "session_moved", "payload": {"session_id": "session:2"}});
    assert_eq!(
        sequence.next(3, moved),
        Next::Forward(Event::SessionMoved {
            session: SessionId::new("session:2"),
            before: None,
        })
    );
    let relabelled = session_event("session_label_changed", json!({"label": "beta"}));
    assert_eq!(
        sequence.next(4, relabelled),
        Next::Forward(Event::Session {
            session: SessionId::new("session:1"),
            event: SessionEvent::LabelChanged {
                label: "beta".into(),
            },
        })
    );
    let bell = session_event(
        "block_event",
        json!({"block_id": "block:1", "name": "bell"}),
    );
    assert!(
        matches!(sequence.next(5, bell), Next::Forward(Event::Session { event: SessionEvent::Other(name), .. }) if name == "block_event")
    );
}

#[test]
fn a_reconnect_reports_whether_the_client_and_the_server_survived() {
    let before = Identity {
        instance: "instance:1".into(),
        client: ClientId::new("client:1"),
    };
    assert_eq!(origin(None, false, "instance:1"), Origin::Connected);
    assert_eq!(origin(Some(&before), true, "instance:1"), Origin::Refreshed);
    assert_eq!(
        origin(Some(&before), false, "instance:1"),
        Origin::ClientReplaced
    );
    assert_eq!(
        origin(Some(&before), true, "instance:2"),
        Origin::ServerRestarted
    );
}

fn welcome(server: u64) -> String {
    json!({
        "type": "welcome",
        "protocol": "rex.control.v1",
        "limits": {"max_message_bytes": 65536},
        "client": {"id": "client:1", "reconnect_token": "secret"},
        "api_revision": server.min(31),
        "api_server_revision": server,
    })
    .to_string()
}

#[test]
fn a_server_outside_the_pinned_revision_is_refused_by_both_revisions() {
    assert!(wire::welcome(&welcome(31)).is_ok());
    for server in [30, 41] {
        let error = wire::welcome(&welcome(server)).unwrap_err();
        assert!(matches!(error, Error::Revision { .. }), "{error}");
        let text = error.to_string();
        assert!(
            text.contains(&format!("revision {server}")) && text.contains("revision 31"),
            "{text}"
        );
    }
}

#[test]
fn hello_names_the_pinned_revision_and_hides_nothing_it_should_not_send() {
    let client = ClientInfo {
        kind: ClientKind::App,
        name: "shoal".into(),
        version: "1".into(),
    };
    let hello: Value = serde_json::from_str(&wire::hello(&client, None).unwrap()).unwrap();
    assert_eq!(hello["api_revision"], 31);
    assert!(hello.get("reconnect_token").is_none(), "{hello}");
    let long = ClientInfo {
        name: "x".repeat(600),
        ..client
    };
    assert!(wire::hello(&long, None).is_err());
}

#[test]
fn a_request_above_the_message_limit_fails_without_sending() {
    let error =
        wire::request("1", "session.view", &json!({"pad": "x".repeat(100)}), 64).unwrap_err();
    assert!(matches!(error, Error::RequestTooLarge { .. }), "{error}");
}

fn bell(seq: u64) -> Update {
    Update::Event {
        seq,
        event: Event::Other("bell".into()),
    }
}

#[tokio::test]
async fn a_caller_past_the_backlog_limit_is_waited_for_until_it_reads_every_update() {
    let (outbox, mut updates) = updates::channel();
    let limit = u64::try_from(MAX_QUEUED_UPDATES).unwrap();
    assert!((1..=limit).all(|seq| outbox.send(bell(seq))));
    assert!(!outbox.send(bell(limit + 1)));
    let drained = outbox.drained();
    tokio::pin!(drained);
    for _ in 0..limit {
        assert!(updates.next().await.is_some());
        assert!(drained.as_mut().now_or_never().is_none());
    }
    assert!(updates.next().await.is_some());
    assert!(drained.now_or_never().is_some());
    assert!(outbox.send(bell(limit + 2)));
}

#[tokio::test]
async fn a_caller_that_drops_its_updates_is_not_waited_for() {
    let (outbox, updates) = updates::channel();
    assert!(outbox.send(bell(1)));
    drop(updates);
    outbox.drained().await;
    assert!(outbox.send(bell(2)));
}
