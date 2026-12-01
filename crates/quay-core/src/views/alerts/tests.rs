use serde_json::json;
use shoal_protocol::{
    alerts::{Alert, AlertKind},
    subscriptions::records::Record,
};

use crate::fixtures::{message, model_with, workspace};

fn to_user(seq: i64, kind: &str, text: &str) -> Alert {
    serde_json::from_value(json!({
        "id": seq, "seq": seq, "created_at": seq, "kind": kind, "sender": "shoal",
        "space": "fix", "space_id": "w1", "message": text, "read": false,
    }))
    .unwrap()
}

#[test]
fn the_screen_lists_the_users_unread_alerts_newest_first() {
    let mut read = to_user(3, "agent_exited", "old news");
    read.read = true;
    let model = model_with(vec![
        Record::Alert(to_user(
            1,
            "push_failed",
            "approval 1.2: push failed; approve it again",
        )),
        Record::Alert(to_user(2, "workspace_done", "fix is done")),
        Record::Alert(read),
        Record::Alert(message(4, &workspace("w1", 1, "fix", 0), "to the agent", 0)),
    ]);
    let alerts = model.screen().alerts;
    let shown: Vec<_> = alerts
        .iter()
        .map(|alert| (alert.kind, alert.text.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            (AlertKind::SpaceDone, "fix is done"),
            (
                AlertKind::PushFailed,
                "approval 1.2: push failed; approve it again"
            ),
        ]
    );
    assert_eq!(alerts[0].space.as_deref(), Some("fix"));
}

#[test]
fn alerts_of_several_machines_come_by_when_they_came() {
    let local = to_user(1000, "workspace_done", "old here");
    let mut remote = to_user(5, "push_failed", "new elsewhere");
    remote.created_at = shoal_protocol::time::UnixTime::from_seconds(2000);
    remote.machine = Some(serde_json::from_value(json!({"id": "m2", "name": "mini"})).unwrap());
    let model = model_with(vec![Record::Alert(local), Record::Alert(remote)]);
    let shown: Vec<_> = (model.screen().alerts.into_iter())
        .map(|alert| (alert.text, alert.machine))
        .collect();
    assert_eq!(
        shown,
        [
            ("new elsewhere".to_owned(), Some("mini".to_owned())),
            ("old here".to_owned(), None),
        ]
    );
}
