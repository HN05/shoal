use serde_json::json;

use super::*;
use shoal_protocol::{alerts::MarkedAlert, files::KeptCopy};

fn told(files: &[&str]) -> Told {
    serde_json::from_value(json!({
        "above": "coordinator", "about": {"space": "child", "name": "child"},
        "for_user": true, "delivery": "delivery-1",
        "record": {"alert": {
            "kind": "workspace_done", "message": "child: done", "files": files, "wakes": true,
        }},
    }))
    .unwrap()
}

#[test]
fn the_outbox_sends_in_the_order_events_came() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    for message in ["first", "second"] {
        let mut event = told(&[]);
        event.record = ToldRecord::Alert {
            kind: AlertKind::SpaceDone,
            wakes: AlertKind::SpaceDone.wakes(),
            message: message.into(),
            files: Vec::new(),
        };
        push_outbox(&tx, &Call::Tell { told: event }).unwrap();
    }
    let mut sent = Vec::new();
    while let Some((seq, call)) = first_outbox(&tx.state()) {
        let Call::Tell { told } = call.unwrap() else {
            panic!("the outbox held another call");
        };
        sent.push(told.record.texts().1);
        remove_outbox(&tx, seq);
    }
    assert_eq!(sent, ["first", "second"]);
}

#[tokio::test]
async fn a_message_no_coordinator_takes_reaches_the_user_from_its_space() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let mut event = told(&[]);
    event.record = ToldRecord::Alert {
        kind: AlertKind::Message,
        wakes: AlertKind::Message.wakes(),
        message: "from elsewhere".into(),
        files: Vec::new(),
    };
    let daemon =
        (crate::stand_in::StandIn::default().without_spaces()).telling_user(&hub.notifications);
    (hub.deliver_told(&daemon, event)).await.unwrap();
    let alerts = hub.notifications.list(true, 10).await.unwrap();
    let [alert] = alerts.as_slice() else {
        panic!("{alerts:?}");
    };
    assert_eq!(
        (alert.sender, alert.space_id.as_ref().map(|id| id.as_str())),
        (Sender::Space, Some("child"))
    );
}

#[tokio::test]
async fn files_relayed_back_to_the_machine_keeping_them_show_their_path() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let here = hub.machine_name(&crate::stand_in::StandIn::default()).await;
    let file = |id: i64, name: &str, copy: serde_json::Value| -> SentFile {
        let mut file = json!({"id": id, "space": "child", "name": name});
        file.as_object_mut()
            .unwrap()
            .extend(copy.as_object().unwrap().clone());
        serde_json::from_value(file).unwrap()
    };
    let kept = file(7, "kept.md", json!({"path": "/shoal/kept.md"}));
    let daemon = (crate::stand_in::StandIn::keeping(vec![kept]).without_spaces())
        .telling_user(&hub.notifications);
    (hub.store)
        .write(|tx| {
            let file = serde_json::from_value(json!({
                "id": 7, "space_id": "child", "parent_id": "00000000-0000-0000-0000-000000000000",
                "path": "/shoal/kept.md", "attached_by": {"kind": "user"},
                "space": "child", "source": "alert", "name": "kept.md", "bytes": 1,
                "created_at": 1,
            }))?;
            shoal_store::test_support::seeds::attached_file(tx, file);
            Ok(())
        })
        .await
        .unwrap();
    let mut event = told(&[]);
    event.record = ToldRecord::Alert {
        kind: AlertKind::Message,
        wakes: AlertKind::Message.wakes(),
        message: "from here".into(),
        files: vec![
            file(7, "kept.md", json!({"machine": here})),
            file(8, "removed.md", json!({"machine": here})),
            file(7, "other.md", json!({"machine": "laptop"})),
        ],
    };
    hub.deliver_told(&daemon, event).await.unwrap();
    let alerts = hub.notifications.list(true, 10).await.unwrap();
    let [alert] = alerts.as_slice() else {
        panic!("{alerts:?}");
    };
    let kept: Vec<_> = (alert.files.iter())
        .map(|file| (file.name.as_str(), file.copy.clone()))
        .collect();
    let laptop = KeptCopy::Elsewhere {
        machine: "laptop".into(),
    };
    let here = KeptCopy::Here {
        path: "/shoal/kept.md".into(),
    };
    assert_eq!(kept, [("kept.md", here), ("other.md", laptop)]);
}

#[test]
fn the_outbox_drops_an_event_another_release_kept_and_sends_the_next() {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    let event = |message: &str| {
        let mut event = told(&[]);
        event.record = ToldRecord::Alert {
            kind: AlertKind::SpaceDone,
            wakes: AlertKind::SpaceDone.wakes(),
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

    let Some((seq, Call::Tell { told })) = next_outbox(&tx).unwrap() else {
        panic!("the outbox sent nothing readable");
    };
    assert_eq!(told.record.texts().1, "current");
    remove_outbox(&tx, seq);
    assert!(next_outbox(&tx).unwrap().is_none());
}

#[tokio::test]
async fn an_event_sent_again_after_its_reply_was_lost_queues_nothing() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let daemon =
        (crate::stand_in::StandIn::default().without_spaces()).telling_user(&hub.notifications);
    let event = told(&[]);
    hub.deliver_told(&daemon, event.clone()).await.unwrap();
    let unread = hub.notifications.list(true, 10).await.unwrap();
    let marks = unread.iter().map(MarkedAlert::of).collect();
    hub.notifications.mark_read(marks).await.unwrap();

    hub.deliver_told(&daemon, event).await.unwrap();

    let alerts = hub.notifications.list(false, 10).await.unwrap();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
}

pub(super) fn outgoing() -> Vec<Outgoing> {
    let call = serde_json::json!({"tell": {"told": {}}});
    let outgoing = |seq, release| Outgoing {
        seq,
        call: crate::kept_messages::kept_by(release, &call),
    };
    vec![outgoing(1, Some("0.26.1")), outgoing(2, None)]
}

#[test]
fn a_relayed_alert_wakes_its_recipient_as_its_sender_said() {
    for wakes in [false, true] {
        let mut event = told(&[]);
        event.record = ToldRecord::Alert {
            kind: AlertKind::Message,
            wakes,
            message: "rebase".into(),
            files: Vec::new(),
        };
        assert_eq!(told_alert(&event, "rebase".into(), Vec::new()).wakes, wakes);
    }
}
