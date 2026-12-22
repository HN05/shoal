use anyhow::Result;
use shoal_daemon_base::alerts::{About, AlertKind, Refused};
use shoal_daemon_base::notifications::Recorded as Queued;
use shoal_protocol::hub::routing::ToldRecord;

use super::*;
use crate::daemon::AlertRecords;
use crate::stand_in::{Fixture, outbox::Outbox};

/// Send `alert` up from the space it is about in one write, which returns
/// what it sent and left to follow before anything follows.
async fn send(
    fixture: &Fixture,
    alert: NewAlert,
    for_user: bool,
    source: Source,
) -> Result<(Sent, FollowUps)> {
    let agents = fixture.daemon.agents.tracked_agents().await;
    let records = fixture.daemon.clone();
    let up = Up {
        alert,
        for_user,
        source,
    };
    (fixture.store())
        .write(move |tx| send_up_in(tx, &*records, &agents, up))
        .await
}

fn done(workspace: &shoal_protocol::model::Workspace) -> NewAlert {
    let about = About::space(&workspace.name, &workspace.id);
    NewAlert::shoal(AlertKind::SpaceDone, about, "Done".into())
}

#[tokio::test]
async fn the_coordinator_here_has_the_alert_once_the_write_returns() {
    let fixture = Fixture::new().await;
    let top = fixture.workspace("top", None).await;
    let child = fixture.workspace("child", Some(&top.id)).await;
    fixture.run_agent(&top.id);
    fixture.run_agent(&child.id);
    let (sent, follow_ups) = send(&fixture, done(&child), true, Source::Agent)
        .await
        .unwrap();
    assert_eq!(fixture.queued(&top.id).await, ["Done"]);
    assert!(sent.alerts.len() == 1 && !sent.user, "{sent:?}");
    assert_eq!(follow_ups, FollowUps::wake(Wake::Messages));
}

struct Refusing(Refused);

impl AlertRecords for Refusing {
    fn queue_alert_in(
        &self,
        _: &Write<'_>,
        _: &SpaceId,
        _: &NewAlert,
        _: bool,
    ) -> Result<Result<Queued, Refused>> {
        Ok(Err(self.0.clone()))
    }
}

#[tokio::test]
async fn space_0_takes_for_the_user_what_a_full_coordinator_refuses() {
    let fixture =
        Fixture::supplying(|daemon| daemon.alert_records = Box::new(Refusing(Refused::Full))).await;
    let top = fixture.workspace("top", None).await;
    let child = fixture.workspace("child", Some(&top.id)).await;
    fixture.run_agent(&top.id);
    let (sent, _) = send(&fixture, done(&child), true, Source::Daemon)
        .await
        .unwrap();
    assert!(sent.user, "{sent:?}");
    let (sent, follow_ups) = send(&fixture, done(&child), false, Source::Daemon)
        .await
        .unwrap();
    assert!(sent.alerts.is_empty() && !sent.user, "{sent:?}");
    assert_eq!(follow_ups, FollowUps::default());
    let listed = fixture.notifications.list(false, 10).await.unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
}

struct Failing;

impl AlertRecords for Failing {
    fn queue_alert_in(
        &self,
        tx: &Write<'_>,
        id: &SpaceId,
        alert: &NewAlert,
        for_user: bool,
    ) -> Result<Result<Queued, Refused>> {
        shoal_daemon_base::alerts::insert(tx, Some(id), alert, for_user)?;
        anyhow::bail!("the disk is full")
    }
}

#[tokio::test]
async fn a_store_failure_rolls_the_whole_write_back() {
    let fixture = Fixture::supplying(|daemon| daemon.alert_records = Box::new(Failing)).await;
    let top = fixture.workspace("top", None).await;
    let child = fixture.workspace("child", Some(&top.id)).await;
    fixture.run_agent(&top.id);
    let error = send(&fixture, done(&child), true, Source::Daemon)
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("the disk is full"),
        "{error:#}"
    );
    assert!(fixture.queued(&top.id).await.is_empty());
    let listed = fixture.notifications.list(false, 10).await.unwrap();
    assert!(listed.is_empty(), "{listed:?}");
}

async fn elsewhere(outbox: &Outbox) -> Fixture {
    let outbox = outbox.clone();
    Fixture::supplying(|daemon| daemon.notice_records = Box::new(outbox)).await
}

#[tokio::test]
async fn an_alert_whose_coordinator_is_elsewhere_goes_to_the_hub_with_its_files() {
    let outbox = Outbox::default();
    let fixture = elsewhere(&outbox).await;
    let far = SpaceId::from("far");
    let child = fixture.workspace("child", Some(&far)).await;
    fixture.run_agent(&child.id);
    let row = serde_json::json!({
        "id": 7, "space_id": child.id, "parent_id": child.id, "path": "/shoal/notes.md",
        "attached_by": {"kind": "user"}, "space": child.name, "source": "alert",
        "name": "notes.md", "bytes": 1, "created_at": 1,
    });
    (fixture.store())
        .write(move |tx| {
            shoal_store::test_support::seeds::attached_file(tx, serde_json::from_value(row)?);
            Ok(())
        })
        .await
        .unwrap();
    let kept = SentFile {
        id: 7,
        space: child.id.clone(),
        name: "notes.md".into(),
        title: None,
        copy: shoal_protocol::files::KeptCopy::Here {
            path: "/shoal/notes.md".into(),
        },
    };
    let relayed = SentFile {
        id: 3,
        copy: shoal_protocol::files::KeptCopy::Elsewhere {
            machine: "laptop".into(),
        },
        ..kept.clone()
    };
    let alert = done(&child).with_files(&[kept.clone(), relayed.clone()]);
    let (sent, follow_ups) = send(&fixture, alert, true, Source::Agent).await.unwrap();
    assert!(sent.passed_up && sent.alerts.is_empty(), "{sent:?}");
    assert_eq!(follow_ups, FollowUps::wake(Wake::HubOutbox));
    let [(told, fallback)] = outbox.events().try_into().unwrap();
    assert_eq!((&told.above, told.past_acting), (&far, false));
    assert_eq!(fallback, Fallback::User);
    let ToldRecord::Alert { files, .. } = told.record else {
        panic!("{:?}", told.record);
    };
    assert_eq!(files, [kept, relayed]);
}

#[tokio::test]
async fn an_agents_event_in_a_space_without_one_goes_past_its_coordinator_elsewhere() {
    let outbox = Outbox::default();
    let fixture = elsewhere(&outbox).await;
    let far = SpaceId::from("far");
    let child = fixture.workspace("child", Some(&far)).await;
    for source in [Source::Agent, Source::Daemon] {
        let (sent, _) = send(&fixture, done(&child), false, source).await.unwrap();
        assert!(sent.passed_up, "{sent:?}");
    }
    let routed: Vec<_> = (outbox.events().into_iter())
        .map(|(told, fallback)| (told.above, told.past_acting, fallback))
        .collect();
    assert_eq!(
        routed,
        [
            (far.clone(), true, Fallback::Log),
            (far, false, Fallback::Log)
        ]
    );
}

#[tokio::test]
async fn space_0_takes_what_no_network_carries_up() {
    let outbox = Outbox {
        alone: true,
        ..Outbox::default()
    };
    let fixture = elsewhere(&outbox).await;
    let child = fixture
        .workspace("child", Some(&SpaceId::from("far")))
        .await;
    let (sent, _) = send(&fixture, done(&child), true, Source::Daemon)
        .await
        .unwrap();
    assert!(sent.user && !sent.passed_up, "{sent:?}");
}

/// Record `alert`, one of Shoal's, in one write, which returns what it
/// sent and left to follow.
async fn notify(fixture: &Fixture, alert: NewAlert) -> Result<(Sent, Alerted)> {
    let agents = fixture.daemon.agents.tracked_agents().await;
    let records = fixture.daemon.clone();
    (fixture.store())
        .write(move |tx| notify_in(tx, &*records, &agents, alert))
        .await
}

#[tokio::test]
async fn a_shoal_alert_goes_up_by_its_kind_or_else_to_the_user() {
    let fixture = Fixture::new().await;
    let top = fixture.workspace("top", None).await;
    let child = fixture.workspace("child", Some(&top.id)).await;
    fixture.run_agent(&top.id);
    let about = || About::space(&child.name, &child.id);
    let exited = NewAlert::shoal(AlertKind::AgentExited, about(), "Exited".into());
    let (sent, alerted) = notify(&fixture, exited).await.unwrap();
    assert!(sent.alerts.len() == 1 && !sent.user, "{sent:?}");
    let messages = Alerted {
        wakes: Wake::Messages.into(),
        user: false,
    };
    assert_eq!(alerted, messages);
    assert_eq!(fixture.queued(&top.id).await, ["Exited"]);

    let blocked = NewAlert::shoal(AlertKind::RecoveryBlocked, about(), "Blocked".into());
    let (sent, alerted) = notify(&fixture, blocked).await.unwrap();
    assert!(sent.user, "{sent:?}");
    assert_eq!(
        alerted,
        Alerted {
            user: true,
            ..Alerted::default()
        }
    );
    assert_eq!(fixture.queued(&top.id).await, ["Exited"]);
    let listed = fixture.notifications.list(false, 10).await.unwrap();
    assert_eq!(listed.len(), 1, "{listed:?}");
}
