use super::*;
use crate::alerts::Outgoing;
use shoal_protocol::{
    alerts::MarkedAlert, protocol::AlertTarget, references::WrittenIn, space_names::SpaceSelector,
};

use crate::{scope::Caller, stand_in::Fixture};

#[tokio::test]
async fn repeated_conflicts_collapse_until_read_and_completed_events_never_do() {
    let fixture = Fixture::new().await;
    let (coordination, daemon) = (&fixture.coordination, &*fixture.daemon);
    let watcher = fixture.notifications.watch();
    for _ in 0..3 {
        coordination
            .notify(
                daemon,
                Some(&"a".into()),
                AlertKind::ResourceBusy,
                "pool busy",
            )
            .await;
    }
    coordination
        .notify(
            daemon,
            Some(&"b".into()),
            AlertKind::ResourceBusy,
            "pool busy",
        )
        .await;
    for _ in 0..2 {
        coordination
            .notify(
                daemon,
                Some(&"a".into()),
                AlertKind::AgentExited,
                "claude exited",
            )
            .await;
    }
    for _ in 0..2 {
        coordination
            .notify(
                daemon,
                Some(&"a".into()),
                AlertKind::HookFailed,
                "workspace removed; hook failed",
            )
            .await;
    }
    assert!(watcher.has_changed().unwrap());
    let unread = fixture.notifications.list(true, 50).await.unwrap();
    let summary: Vec<_> = unread
        .iter()
        .map(|n| (n.space.as_deref(), n.kind, n.message.as_str()))
        .collect();
    assert_eq!(
        summary,
        [
            (Some("a"), AlertKind::ResourceBusy, "pool busy"),
            (Some("b"), AlertKind::ResourceBusy, "pool busy"),
            (Some("a"), AlertKind::AgentExited, "claude exited"),
            (Some("a"), AlertKind::AgentExited, "claude exited"),
            (
                Some("a"),
                AlertKind::HookFailed,
                "workspace removed; hook failed"
            ),
            (
                Some("a"),
                AlertKind::HookFailed,
                "workspace removed; hook failed"
            ),
        ]
    );
    assert_eq!(fixture.notifications.unread().await.unwrap(), 6);
    assert_eq!(
        fixture.notifications.list(true, 2).await.unwrap()[1].id,
        unread[1].id
    );
    let last = unread.last().unwrap().id;
    fixture
        .notifications
        .mark_read(unread.iter().map(MarkedAlert::of).collect())
        .await
        .unwrap();
    assert!(
        fixture
            .notifications
            .list(true, 50)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        fixture.notifications.list(false, 50).await.unwrap().len(),
        6
    );
    assert_eq!(
        fixture.notifications.list(false, 1).await.unwrap()[0].id,
        last
    );
    coordination
        .notify(
            daemon,
            Some(&"a".into()),
            AlertKind::ResourceBusy,
            "pool busy",
        )
        .await;
    let past = |here| shoal_protocol::alerts::AlertCursor {
        here,
        ..Default::default()
    };
    let after = fixture
        .notifications
        .after(&past(last), 50, None)
        .await
        .unwrap();
    assert_eq!(after.len(), 1);
    assert!(after[0].id > last && !after[0].read);
    assert_eq!(fixture.notifications.clear().await.unwrap().cleared, 7);
    assert!(
        fixture
            .notifications
            .list(false, 50)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(fixture.notifications.unread().await.unwrap(), 0);
    coordination
        .notify(daemon, None, AlertKind::AgentExited, "claude exited")
        .await;
    let next = (fixture
        .notifications
        .after(&past(after[0].id), 50, None)
        .await)
        .unwrap();
    assert_eq!(next.len(), 1);
}

#[tokio::test]
async fn a_failed_state_report_alerts_one_line_that_fits() {
    let fixture = &Fixture::new().await;
    let workspace = fixture.workspace("reporter", None).await;
    let error = format!("first\nsecond {}", "x".repeat(600));
    fixture
        .coordination
        .report_state_failure(&**fixture, &SpaceSelector::id(&workspace.id), &error)
        .await
        .unwrap();
    let unread = fixture.notifications.list(true, 50).await.unwrap();
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].kind, AlertKind::StateReportFailed);
    assert_eq!(unread[0].space.as_deref(), Some("reporter"));
    assert!(crate::validate::message(&unread[0].message).is_ok());
    assert!(
        unread[0].message.contains("first second x"),
        "{}",
        unread[0].message
    );
}

#[tokio::test]
async fn an_event_named_alone_takes_no_workspace_that_shares_its_name() {
    let fixture = &Fixture::new().await;
    fixture.workspace("fix", None).await;

    (fixture.coordination.notify(
        &**fixture,
        Some(&"fix".into()),
        AlertKind::QueueFailed,
        "did not start",
    ))
    .await;

    let [notification] = &fixture.notifications.list(true, 10).await.unwrap()[..] else {
        panic!("one notification");
    };
    assert_eq!(notification.space.as_deref(), Some("fix"));
    assert_eq!(notification.space_id, None);
}

async fn logged_alerts(fixture: &Fixture, space: &SpaceId) -> Vec<Vec<i64>> {
    let id = space.clone();
    let logged =
        (fixture.store()).read(move |db| shoal_store::test_support::journal::records(db, &id));
    (logged.await.unwrap().into_iter())
        .map(|(_, record)| record)
        .filter(|record| !record["alert"].is_null())
        .map(|record| serde_json::from_value(record["alert"]["alerts"].clone()).unwrap())
        .collect()
}

#[tokio::test]
async fn a_space_s_log_names_each_alert_it_sent_up_or_down() {
    use shoal_protocol::protocol::AlertTarget;
    let fixture = Fixture::new().await;
    let parent = fixture.workspace("parent", None).await;
    let child = fixture.workspace("child", Some(&parent.id)).await;
    let send = async |from: Option<&SpaceId>, to: AlertTarget, text: &str| {
        let caller = Caller::of_space(SpaceId::or_root(from));
        let sent = (fixture.coordination).send_alert(
            &*fixture.daemon,
            &caller,
            to,
            Outgoing::text(text.into()),
        );
        sent.await.unwrap().alerts
    };
    let to_child = || AlertTarget::Space {
        space: SpaceSelector::id(&child.id),
    };
    let down = send(Some(&parent.id), to_child(), "Stop the dev server").await;
    send(None, to_child(), "Rebase onto main").await;
    let up = send(Some(&child.id), AlertTarget::Up, "Done").await;
    assert_eq!(logged_alerts(&fixture, &parent.id).await, [down]);
    assert_eq!(logged_alerts(&fixture, &child.id).await, [up]);
}

#[tokio::test]
async fn a_sent_alert_wakes_its_recipient_only_when_its_sender_says_so() {
    use shoal_protocol::protocol::AlertTarget;
    let fixture = Fixture::new().await;
    let parent = fixture.workspace("parent", None).await;
    let child = fixture.workspace("child", Some(&parent.id)).await;
    let caller = Caller::of_space(parent.id.clone());
    for (text, wake) in [("Network is back", false), ("Stop the dev server", true)] {
        let to = AlertTarget::Space {
            space: SpaceSelector::id(&child.id),
        };
        let outgoing = Outgoing {
            wake,
            ..Outgoing::text(text.into())
        };
        let sent = fixture
            .coordination
            .send_alert(&*fixture.daemon, &caller, to, outgoing);
        sent.await.unwrap();
    }
    let state = fixture.store().state();
    let kept = shoal_daemon_base::alerts::of_recipient(&state, Some(&child.id));
    let wakes: Vec<_> = (kept.iter())
        .map(|kept| (kept.message(), kept.wakes))
        .collect();
    assert_eq!(
        wakes,
        [("Network is back", false), ("Stop the dev server", true)]
    );
}

struct LeftMeanwhile(Box<dyn crate::daemon::Messages>);

impl crate::daemon::Messages for LeftMeanwhile {
    fn queue_alert<'a>(
        &'a self,
        id: &'a SpaceId,
        alert: NewAlert,
        for_user: bool,
    ) -> futures_util::future::BoxFuture<'a, Result<i64>> {
        self.0.queue_alert(id, alert, for_user)
    }

    fn mark_messages_delivered<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        _: Vec<MarkedAlert>,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        let refused = crate::refusal::Refusal::absent(selector, format!("no space {selector}"));
        Box::pin(async { Err(refused.into()) })
    }
}

#[tokio::test]
async fn a_listed_mark_whose_space_leaves_meanwhile_names_no_absent_space() {
    use shoal_protocol::{
        alerts::{ListedOn, MarkedOn},
        protocol::{AlertTarget, AlertsFor},
    };
    let fixture = Fixture::supplying(|daemon| {
        let messages = std::mem::replace(&mut daemon.messages, Box::new(shoal_daemon_base::Absent));
        daemon.messages = Box::new(LeftMeanwhile(messages));
    })
    .await;
    let (coordination, daemon) = (&fixture.coordination, &*fixture.daemon);
    let work = fixture.workspace("work", None).await;
    let space = SpaceSelector::id(&work.id);
    let to = AlertTarget::Space {
        space: space.clone(),
    };
    let sent = coordination.send_alert(daemon, Caller::root(), to, Outgoing::text("listed".into()));
    sent.await.unwrap();
    let to = AlertsFor::Space { space };
    let listed = coordination
        .alerts_for(daemon, Caller::root(), to, false, 10)
        .await;
    let on = MarkedOn::Listed(ListedOn {
        space: work.id.clone(),
        machine: None,
    });

    let marks = listed.unwrap().iter().map(MarkedAlert::of).collect();
    let marked =
        coordination.mark_alerts_read(daemon, Caller::root(), marks, Default::default(), Some(on));
    let refused = marked.await.unwrap_err();

    assert_eq!(crate::refusal::Refusal::absent_space(&refused), None);
    let message = format!("{refused:#}");
    assert!(
        message.contains("left the machine that listed"),
        "{message}"
    );
}

#[tokio::test]
async fn a_job_step_reaches_no_inbox_by_an_alert_or_a_thread() {
    use shoal_protocol::threads::ThreadOpening;
    let fixture = Fixture::new().await;
    let (coordination, daemon) = (&fixture.coordination, &*fixture.daemon);
    let job = fixture.workspace("job", None).await.id;
    let below = job.clone();
    (fixture.store())
        .write(move |tx| shoal_store::test_support::seeds::parent(tx, &below, &SpaceId::system()))
        .await
        .unwrap();
    let step = Caller::of_space(job.clone());
    let itself = AlertTarget::Space {
        space: SpaceSelector::id(&job),
    };
    for to in [AlertTarget::Up, itself] {
        let sent = coordination.send_alert(daemon, &step, to, Outgoing::text("Merge me".into()));
        let refused = sent.await.unwrap_err().to_string();
        assert!(refused.contains("machine's own work"), "{refused}");
    }
    let opening = ThreadOpening {
        body: Some("Merge me".into()),
        ..ThreadOpening::named("A question")
    };
    let opened = coordination.open_thread(daemon, &step, opening, None, None, &WrittenIn::HERE);
    let refused = opened.await.unwrap_err().to_string();
    assert!(refused.contains("machine's own work"), "{refused}");
    assert!(fixture.queued(&job).await.is_empty());
    assert_eq!(fixture.notifications.unread().await.unwrap(), 0);
}
