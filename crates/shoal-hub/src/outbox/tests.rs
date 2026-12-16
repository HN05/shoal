use super::*;
use crate::telling::tests::told;
use shoal_protocol::{alerts::AlertKind, hub::routing::ToldRecord};

#[test]
fn the_outbox_sends_in_the_order_events_came() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    for message in ["first", "second"] {
        let mut event = told(&[]);
        event.record = ToldRecord::Alert {
            kind: AlertKind::SpaceDone,
            message: message.into(),
            files: Vec::new(),
        };
        push_outbox(&tx, &Call::Tell { told: event }).unwrap();
    }
    let mut sent = Vec::new();
    while let Some((seq, call)) = first_outbox(&tx.state(), false) {
        let Call::Tell { told } = call.unwrap() else {
            panic!("the outbox held another call");
        };
        sent.push(told.record.texts().1);
        remove_outbox(&tx, seq);
    }
    assert_eq!(sent, ["first", "second"]);
}

#[test]
fn the_outbox_drops_an_event_another_release_kept_and_sends_the_next() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    let event = |message: &str| {
        let mut event = told(&[]);
        event.record = ToldRecord::Alert {
            kind: AlertKind::SpaceDone,
            message: message.into(),
            files: Vec::new(),
        };
        Call::Tell { told: event }
    };
    let stale = crate::kept_messages::kept_by(None, &event("stale"));
    tx.put(
        &OutboxWriter::new(),
        Outgoing {
            seq: 1,
            call: stale,
        },
    );
    push_outbox(&tx, &event("current")).unwrap();

    let Some((seq, Call::Tell { told })) = next_outbox(&tx, false).unwrap() else {
        panic!("the outbox sent nothing readable");
    };
    assert_eq!(told.record.texts().1, "current");
    remove_outbox(&tx, seq);
    assert!(next_outbox(&tx, false).unwrap().is_none());
}

pub(super) fn outgoing() -> Vec<Outgoing> {
    let call = serde_json::json!({"tell": {"told": {}}});
    let outgoing = |seq, release| Outgoing {
        seq,
        call: crate::kept_messages::kept_by(release, &call),
    };
    vec![outgoing(1, Some("0.26.1")), outgoing(2, None)]
}
