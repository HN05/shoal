use shoal_daemon_base::alerts::{About, AlertKind};
use shoal_protocol::{events::ShoalEventKind, log::LogEntry};

use super::*;
use crate::stand_in::Fixture;
use shoal_daemon_base::conditions::{self, Condition, Ongoing};

fn sleeping() -> NewAlert {
    let kind = AlertKind::SystemShutdown;
    NewAlert::shoal(kind, About::default(), "The system shuts down".into())
}

async fn tell(fixture: &Fixture) -> Sent {
    (fixture.coordination)
        .tell_machine(&*fixture.daemon, sleeping())
        .await
        .unwrap()
}

#[tokio::test]
async fn the_owner_and_each_agent_running_here_hear_once_whatever_the_tree() {
    let fixture = Fixture::new().await;
    let top = fixture.workspace("top", None).await;
    let child = fixture.workspace("child", Some(&top.id)).await;
    let beside = fixture.workspace("beside", None).await;
    let idle = fixture.workspace("idle", None).await;
    for running in [&top, &child, &beside] {
        fixture.run_agent(&running.id);
    }
    let sent = tell(&fixture).await;
    assert!(sent.user && sent.alerts.len() == 4, "{sent:?}");
    for running in [&top, &child, &beside] {
        assert_eq!(fixture.queued(&running.id).await, ["The system shuts down"]);
    }
    assert!(fixture.queued(&idle.id).await.is_empty());
    let owners = fixture.notifications.list(false, 10).await.unwrap();
    assert_eq!(owners.len(), 1, "{owners:?}");
}

#[tokio::test]
async fn an_agent_hears_a_machines_news_without_a_turn_of_its_own() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("space", None).await;
    fixture.run_agent(&space.id);
    assert!(sleeping().wakes);
    tell(&fixture).await;
    let state = fixture.store().state();
    let kept = shoal_daemon_base::alerts::unread_of(&state, Some(&space.id));
    assert_eq!(kept.len(), 1);
    assert!(!kept[0].wakes, "{:?}", kept[0].message());
}

#[tokio::test]
async fn the_machines_log_keeps_its_news() {
    let fixture = Fixture::new().await;
    tell(&fixture).await;
    let shown = shoal_daemon_base::events::shoal_log::read(
        fixture.store(),
        shoal_protocol::log::LogFilter::All,
        10,
    );
    let entries = shown.await.unwrap().entries;
    let news: Vec<_> = (entries.iter())
        .filter_map(|entry| match entry {
            LogEntry::Shoal(event) if event.details.kind == ShoalEventKind::MachineNews => {
                event.details.news.clone()
            }
            _ => None,
        })
        .collect();
    assert_eq!(news.len(), 1, "{news:?}");
    assert_eq!(news[0].kind, AlertKind::SystemShutdown);
    assert_eq!(news[0].message, "The system shuts down");
}

/// What each of the owner and `space` has unread of a condition.
async fn heard(fixture: &Fixture, space: &shoal_ids::space_ids::SpaceId) -> (usize, usize) {
    let owner = fixture.notifications.unread().await.unwrap();
    (owner as usize, fixture.queued(space).await.len())
}

#[tokio::test]
async fn an_ongoing_condition_is_news_once_until_it_clears() {
    let fixture = Fixture::new().await;
    let early = fixture.workspace("early", None).await.id;
    let late = fixture.workspace("late", None).await.id;
    fixture.run_agent(&early);
    let low = |free: &str| {
        let ongoing = Ongoing::new(Condition::LowDisk, "/home");
        let text = format!("{free} free at /home");
        NewAlert::shoal(AlertKind::LoadWarning, About::default(), text).while_ongoing(ongoing)
    };
    let tell = async |alert| {
        let told = fixture.coordination.tell_machine(&*fixture.daemon, alert);
        told.await.unwrap()
    };
    tell(low("9 GiB")).await;
    tell(low("8 GiB")).await;
    assert_eq!(heard(&fixture, &early).await, (1, 1));
    // An agent that starts meanwhile hears of it too, alone.
    fixture.run_agent(&late);
    tell(low("7 GiB")).await;
    assert_eq!(heard(&fixture, &early).await, (1, 1));
    assert_eq!(fixture.queued(&late).await, ["7 GiB free at /home"]);
    let ended = conditions::ended(&fixture.store().state(), Condition::LowDisk, |_| false);
    (fixture.store())
        .write(move |tx| {
            conditions::clear(tx, &ended);
            Ok(())
        })
        .await
        .unwrap();
    tell(low("6 GiB")).await;
    assert_eq!(heard(&fixture, &early).await, (2, 2));
}

#[tokio::test]
async fn a_stop_for_the_machine_tells_whom_the_spaces_own_alert_does_not() {
    let fixture = Fixture::new().await;
    let coordinator = fixture.workspace("coordinator", None).await.id;
    let stopped = fixture.workspace("stopped", Some(&coordinator)).await.id;
    let bystander = fixture.workspace("bystander", None).await.id;
    for space in [&coordinator, &stopped, &bystander] {
        fixture.run_agent(space);
    }
    let text = "Shoal stopped claude".to_owned();
    let news =
        NewAlert::shoal(AlertKind::WorkStopped, About::default(), text).also_of(stopped.clone());
    let told = fixture.coordination.tell_machine(&*fixture.daemon, news);
    told.await.unwrap();
    assert_eq!(heard(&fixture, &bystander).await, (1, 1));
    assert_eq!(heard(&fixture, &coordinator).await, (1, 0));
    assert_eq!(heard(&fixture, &stopped).await, (1, 0));
}

#[tokio::test]
async fn only_the_owners_copy_names_what_to_do() {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("space", None).await.id;
    fixture.run_agent(&space);
    let news = sleeping().for_owner("Continue with shoal resume --all");
    let told = fixture.coordination.tell_machine(&*fixture.daemon, news);
    told.await.unwrap();
    assert_eq!(fixture.queued(&space).await, ["The system shuts down"]);
    let owners = fixture.notifications.list(false, 10).await.unwrap();
    let owners: Vec<_> = owners.iter().map(|alert| &alert.message).collect();
    assert_eq!(
        owners,
        ["The system shuts down. Continue with shoal resume --all"]
    );
}
