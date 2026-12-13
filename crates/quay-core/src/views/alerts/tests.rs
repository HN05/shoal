use serde_json::json;
use shoal_protocol::{alerts::AlertKind, subscriptions::records::Record};

use crate::{
    Msg,
    fixtures::{alert, message, model_with, space, workspace},
};

#[test]
fn the_screen_lists_the_users_unread_alerts_newest_first() {
    let mut read = alert(3, "agent_exited", "old news");
    read.read = true;
    let model = model_with(vec![
        Record::Alert(alert(
            1,
            "push_failed",
            "approval 1.2: push failed; approve it again",
        )),
        Record::Alert(alert(2, "workspace_done", "fix is done")),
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
    let local = alert(1000, "workspace_done", "old here");
    let mut remote = alert(5, "push_failed", "new elsewhere");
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

#[test]
fn an_alert_marked_read_leaves_the_list_before_the_daemon_answers() {
    let mut model = model_with(vec![
        Record::Alert(alert(1, "push_failed", "push failed")),
        Record::Alert(alert(2, "workspace_done", "fix is done")),
    ]);
    let newest = model.screen().alerts.remove(0);
    model.update(newest.read.msg);
    let left: Vec<_> = (model.screen().alerts.into_iter())
        .map(|alert| alert.text)
        .collect();
    assert_eq!(left, ["push failed"]);
}

#[test]
fn the_screen_marks_every_alert_it_lists_as_read_at_once() {
    let mut model = model_with(vec![
        Record::Alert(alert(1, "push_failed", "push failed")),
        Record::Alert(alert(2, "workspace_done", "fix is done")),
    ]);
    let read_all = model.screen().read_alerts.expect("alerts to mark");
    assert!(
        matches!(&read_all.msg, Msg::ReadAlerts(marked) if marked.len() == 2),
        "{read_all:?}"
    );
    model.update(read_all.msg);
    let screen = model.screen();
    assert!(screen.alerts.is_empty() && screen.read_alerts.is_none());
}

#[test]
fn an_alert_opens_its_space_while_the_replica_holds_it() {
    let about = Record::Alert(alert(1, "workspace_done", "fix is done"));
    let gone = model_with(vec![about.clone()]);
    assert!(gone.screen().alerts[0].open.is_none());
    let held = model_with(vec![about, space(workspace("w1", 1, "fix", 0))]);
    let open = held.screen().alerts[0]
        .open
        .clone()
        .expect("a space to open");
    assert!(
        matches!(&open.msg, Msg::SelectSpace(space) if space.as_str() == "w1"),
        "{open:?}"
    );
}
