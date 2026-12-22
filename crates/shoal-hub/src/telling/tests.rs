use serde_json::json;

use super::*;
use shoal_protocol::{alerts::MarkedAlert, files::KeptCopy};

pub(crate) fn told(files: &[&str]) -> Told {
    serde_json::from_value(json!({
        "above": "coordinator", "about": {"space": "child", "name": "child"},
        "for_user": true, "delivery": "delivery-1",
        "record": {"alert": {
            "kind": "workspace_done", "message": "child: done", "files": files, "wakes": true,
        }},
    }))
    .unwrap()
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

#[tokio::test]
async fn a_thread_s_note_for_workspaces_reaches_a_workspace_s_agent_and_no_chat_s() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let workspace = shoal_protocol::test_support::workspace("fix", "repo", "fix", root.path());
    let spaces = [
        (shoal_protocol::test_support::space(&workspace), true),
        (
            shoal_protocol::test_support::chat("plan", None, "chat", root.path()),
            false,
        ),
    ];
    for (space, noted) in spaces {
        let daemon = crate::stand_in::StandIn::default().having(space.clone());
        let mut event = told(&[]);
        event.above = space.id.clone();
        event.record = ToldRecord::Thread {
            kind: AlertKind::ThreadPosted,
            agent: "Which port?".into(),
            user: "child asks: Which port?".into(),
            workspace_note: " Run `shoal thread switch`.".into(),
            files: Vec::new(),
        };
        hub.deliver_told(&daemon, event).await.unwrap();
        let [(id, alert)] = daemon.alerts().try_into().unwrap();
        assert_eq!(id, space.id);
        let expected = if noted {
            "Which port? Run `shoal thread switch`."
        } else {
            "Which port?"
        };
        assert_eq!(alert.message, expected);
    }
}
