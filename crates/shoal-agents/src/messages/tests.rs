use shoal_daemon_base::alerts::{self, AlertKind, MAX_UNREAD, MAX_UNREAD_BYTES, NewAlert, Refused};
use shoal_protocol::{alerts::MarkedAlert, model::Workspace, space_names::SpaceSelector};

use super::{mark_delivered, offer_in, queue_shoal_message};
use crate::{follow_ups::FollowUps, stand_in::Fixture};
use shoal_daemon_base::signals::Wake;
use shoal_ids::delivery_ids::DeliveryId;

/// Check that what the agent of `workspace` receives of its unread alerts
/// stays within their limit.
async fn assert_fits_one_delivery(fixture: &Fixture, workspace: &Workspace) {
    let unread = fixture
        .agents
        .unread_messages(&workspace.id)
        .await
        .unwrap()
        .alerts;
    let delivered = serde_json::to_vec(&unread).unwrap();
    assert!(
        delivered.len() <= MAX_UNREAD_BYTES,
        "{} alerts take {} bytes",
        unread.len(),
        delivered.len()
    );
}

#[tokio::test]
async fn an_alert_that_waits_for_the_next_turn_wakes_only_once_queued_to_wake() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("receiver").await;
    let queue = |wakes| {
        let alert = NewAlert::shoal(
            AlertKind::Message,
            alerts::About::default(),
            "Memory is high".into(),
        );
        (fixture.agents).queue_alert(&*fixture.daemon, &workspace.id, alert.waking(wakes), false)
    };
    let wakes = || async {
        fixture
            .agents
            .unread_messages(&workspace.id)
            .await
            .unwrap()
            .wakes
    };
    // Work running in the workspace does not make it wake.
    fixture.execution(&workspace, "command", None).await;
    queue(false).await.unwrap();
    assert!(!wakes().await);
    let mut changed = fixture.agents.signals.watch_messages();
    changed.borrow_and_update();
    queue(false).await.unwrap();
    assert!(!changed.has_changed().unwrap());
    // Queued to wake, it wakes and stays so.
    queue(true).await.unwrap();
    assert!(changed.has_changed().unwrap());
    assert!(wakes().await);
    queue(false).await.unwrap();
    assert!(wakes().await);
    let space = SpaceSelector::id(&workspace.id);
    let unread = fixture
        .agents
        .agent_messages(&*fixture.daemon, &space)
        .await;
    assert_eq!(unread.unwrap().len(), 1);
}

#[tokio::test]
async fn unread_alerts_that_json_escapes_still_fit_one_delivery() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace(&"🦀".repeat(40)).await;
    let mut queued = 0;
    loop {
        let text = format!("{queued}{}", "\t".repeat(500));
        let alert = NewAlert::shoal(AlertKind::Message, Default::default(), text);
        if fixture
            .agents
            .queue_alert(&*fixture.daemon, &workspace.id, alert, false)
            .await
            .is_err()
        {
            break;
        }
        queued += 1;
    }
    assert!(queued > 0);
    assert_fits_one_delivery(&fixture, &workspace).await;
}

fn text(text: String) -> NewAlert {
    NewAlert::shoal(AlertKind::Message, Default::default(), text)
}

#[tokio::test]
async fn an_alert_too_large_to_deliver_is_refused_before_it_is_recorded() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("receiver").await;
    let (id, records) = (workspace.id.clone(), fixture.agents.records.clone());
    let (first, refused, kept, next) = (fixture.agents.store)
        .write(move |tx| {
            let half = MAX_UNREAD_BYTES / 2;
            let first = offer_in(tx, &*records, &id, &text("a".repeat(half)), false)?;
            let refused = offer_in(tx, &*records, &id, &text("b".repeat(half)), false)?;
            let kept = alerts::every(&tx.state()).len();
            let next = offer_in(tx, &*records, &id, &text("c".into()), false)?;
            Ok((first.unwrap().id, refused.err(), kept, next.unwrap().id))
        })
        .await
        .unwrap();
    assert_eq!(refused, Some(Refused::Oversized));
    assert_eq!(kept, 1);
    assert_eq!(next, first + 1, "the refused alert took no number");
}

#[tokio::test]
async fn a_space_holding_its_limit_of_unread_alerts_refuses_another() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("receiver").await;
    let (id, records) = (workspace.id.clone(), fixture.agents.records.clone());
    let refused = (fixture.agents.store)
        .write(move |tx| {
            for n in 0..MAX_UNREAD {
                offer_in(tx, &*records, &id, &text(n.to_string()), false)?.unwrap();
            }
            Ok(offer_in(tx, &*records, &id, &text("one more".into()), false)?.err())
        })
        .await
        .unwrap();
    assert_eq!(refused, Some(Refused::Full));
}

/// News of the machine, as its agents hear it.
fn news(text: String) -> NewAlert {
    NewAlert::shoal(AlertKind::SystemShutdown, Default::default(), text).waking(false)
}

#[tokio::test]
async fn the_machines_oldest_news_gives_way_in_a_full_inbox() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("receiver").await;
    let (id, records) = (workspace.id.clone(), fixture.agents.records.clone());
    let third = MAX_UNREAD_BYTES / 3;
    let unread = (fixture.agents.store)
        .write(move |tx| {
            let mut kept = Vec::new();
            let mut offer = |alert: NewAlert| {
                let offered = offer_in(tx, &*records, &id, &alert, false)?;
                let state = tx.state();
                let unread = alerts::unread_of(&state, Some(&id));
                let texts = unread.iter().map(|kept| kept.message().to_owned());
                kept.push((offered.err(), texts.collect::<Vec<_>>()));
                anyhow::Ok(())
            };
            offer(text("first".into()))?;
            for n in 0..MAX_UNREAD {
                offer(news(n.to_string()))?;
            }
            // By their bytes, too, all the news goes before a message does.
            offer(text("a".repeat(third)))?;
            offer(text("b".repeat(third)))?;
            offer(news("n".repeat(third / 2)))?;
            offer(text("c".repeat(third / 2)))?;
            offer(text("d".repeat(third)))?;
            Ok(kept)
        })
        .await
        .unwrap();
    let (refused, held) = &unread[MAX_UNREAD];
    assert_eq!((refused, held.len()), (&None, MAX_UNREAD));
    assert_eq!((&*held[0], &*held[1]), ("first", "1"));
    let (refused, held) = &unread[unread.len() - 2];
    assert_eq!(refused, &None);
    assert!(!held.iter().any(|text| text.starts_with('n')), "{held:?}");
    let (refused, after) = unread.last().unwrap();
    assert_eq!(refused, &Some(Refused::Oversized));
    assert_eq!(after, held, "a refusal displaces nothing");
}

#[tokio::test]
async fn a_backlog_beyond_the_limit_reaches_its_agent_over_several_deliveries() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace(&"🦀".repeat(40)).await;
    // What an earlier release queued, which the migration keeps whatever
    // it takes once each alert names its recipient.
    let id = workspace.id.clone();
    (fixture.agents.store)
        .write(move |tx| {
            for n in 0..50 {
                let text = format!("{n}{}", "\t".repeat(500));
                let alert = NewAlert::shoal(AlertKind::Message, Default::default(), text);
                alerts::insert(tx, Some(&id), &alert, false)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let to = SpaceSelector::id(&workspace.id);
    let mut delivered = Vec::new();
    for _ in 0..50 {
        let unread = fixture
            .agents
            .unread_messages(&workspace.id)
            .await
            .unwrap()
            .alerts;
        if unread.is_empty() {
            break;
        }
        let bytes = serde_json::to_vec(&unread).unwrap().len();
        assert!(bytes <= MAX_UNREAD_BYTES, "{bytes} bytes");
        let read: Vec<_> = unread
            .iter()
            .map(shoal_protocol::alerts::MarkedAlert::of)
            .collect();
        (fixture
            .agents
            .mark_agent_messages_delivered(&*fixture.daemon, &to, read.clone()))
        .await
        .unwrap();
        delivered.extend(read);
    }
    assert_eq!(delivered.len(), 50);
}

#[tokio::test]
async fn a_delivery_of_an_alert_whose_number_another_took_since_reads_neither() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("worker").await;
    let id = workspace.id.clone();
    let number = (fixture.agents.store)
        .write(move |tx| {
            let alert = NewAlert::shoal(AlertKind::Message, Default::default(), "newer".into());
            alerts::insert(tx, Some(&id), &alert, false)
        })
        .await
        .unwrap();
    let to = SpaceSelector::id(&workspace.id);
    // The agent received an earlier alert by this number, at another place.
    let stale = shoal_protocol::alerts::MarkedAlert {
        id: number,
        seq: -1,
    };
    (fixture
        .agents
        .mark_agent_messages_delivered(&*fixture.daemon, &to, vec![stale]))
    .await
    .unwrap();
    let unread = fixture.agents.unread_messages(&workspace.id).await.unwrap();
    assert_eq!(unread.alerts.len(), 1);
}

#[tokio::test]
async fn space_0_takes_what_is_for_the_user_as_the_users_alert() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("worker").await;
    let alert = |text: &str| NewAlert::shoal(AlertKind::SpaceDone, Default::default(), text.into());
    let (agents, root) = (&fixture.agents, shoal_ids::space_ids::SpaceId::root());
    let marked = agents
        .alert_party(&*fixture.daemon, &root, alert("marked"), false)
        .await;
    assert_eq!(marked.unwrap(), None);
    let done = agents
        .alert_party(&*fixture.daemon, &root, alert("done"), true)
        .await;
    assert!(done.unwrap().is_some());
    let told = agents
        .alert_party(&*fixture.daemon, &workspace.id, alert("told"), false)
        .await;
    assert!(told.unwrap().is_some());
    let user = agents.notifications.list(false, 10).await.unwrap();
    let user: Vec<_> = user.into_iter().map(|alert| alert.message).collect();
    assert_eq!(user, ["done"]);
    let unread = agents.unread_messages(&workspace.id).await.unwrap().alerts;
    let unread: Vec<_> = unread.into_iter().map(|alert| alert.message).collect();
    assert_eq!(unread, ["told"]);
}

#[tokio::test]
async fn a_new_alert_wakes_the_waits_for_alerts_and_its_delivery_the_agents() {
    let fixture = Fixture::new().await;
    let id = fixture.workspace("receiver").await.id;
    let records = fixture.agents.records.clone();
    let follow_ups = (fixture.agents.store)
        .write(move |tx| {
            let queue = || queue_shoal_message(tx, &*records, &id, AlertKind::Message, "Hi");
            let (new, repeated) = (queue()?, queue()?);
            let unread = super::store::unread(&tx.read(), &id)?.alerts;
            let marks = unread.iter().map(MarkedAlert::of).collect();
            let delivered = mark_delivered(tx, &id, marks)?;
            Ok((new, repeated, delivered))
        })
        .await
        .unwrap();
    assert_eq!(
        follow_ups,
        (
            FollowUps::wake(Wake::Messages),
            FollowUps::default(),
            FollowUps::wake(Wake::Agents)
        )
    );
}

#[tokio::test]
async fn waking_unread_tells_shoals_notices_from_alerts_to_answer() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("blocked").await;
    let child = fixture.workspace("child").await;
    let waking = || async {
        let id = workspace.id.clone();
        super::waking_unread(&fixture.agents.store.state(), &id)
    };
    assert_eq!(waking().await, super::WakingUnread::Nothing);
    let notice = crate::queue::blockers::STOPPED_BLOCKED.to_owned();
    (fixture.agents)
        .queue_agent_message(
            &*fixture.daemon,
            &workspace.id,
            AlertKind::SpaceBlocked,
            notice,
        )
        .await
        .unwrap();
    let reminder = "You have been idle for 60 minutes.".to_owned();
    (fixture.agents)
        .queue_agent_message(
            &*fixture.daemon,
            &workspace.id,
            AlertKind::IdleWake,
            reminder,
        )
        .await
        .unwrap();
    (fixture.agents)
        .queue_agent_message(
            &*fixture.daemon,
            &workspace.id,
            AlertKind::Message,
            "Later".into(),
        )
        .await
        .unwrap();
    let notices = waking().await;
    assert_eq!(
        notices,
        super::WakingUnread::Notices,
        "its stop's notice, an idle reminder and a next turn's alert"
    );
    let about = alerts::About {
        id: Some(child.id.clone()),
        ..alerts::About::default()
    };
    let blocked_below = NewAlert::shoal(AlertKind::SpaceBlocked, about, "Child is blocked".into());
    (fixture.agents)
        .queue_alert(&*fixture.daemon, &workspace.id, blocked_below, false)
        .await
        .unwrap();
    let below = waking().await;
    assert_eq!(
        below,
        super::WakingUnread::Alerts,
        "a space below's blocked notice"
    );
}

/// An alert that stands for the delivery `delivery` from another machine.
fn delivered(delivery: &str) -> NewAlert {
    NewAlert {
        delivery: Some(DeliveryId::from(delivery)),
        ..NewAlert::shoal(AlertKind::IssueShared, Default::default(), "both".into())
    }
}

/// Mark every unread alert of `workspace` as its agent's delivery does.
async fn read_all(fixture: &Fixture, workspace: &Workspace) {
    let unread = (fixture.agents.unread_messages(&workspace.id).await)
        .unwrap()
        .alerts;
    let marks = unread.iter().map(MarkedAlert::of).collect();
    let to = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .mark_agent_messages_delivered(&*fixture.daemon, &to, marks))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_delivery_sent_again_after_its_agent_read_it_queues_nothing() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("receiver").await;
    let queue = || {
        (fixture.agents).queue_alert(
            &*fixture.daemon,
            &workspace.id,
            delivered("overlap: space receiver"),
            false,
        )
    };
    let first = queue().await.unwrap();
    read_all(&fixture, &workspace).await;

    let again = queue().await.unwrap();

    assert_eq!(again, first);
    let unread = fixture.agents.unread_messages(&workspace.id).await.unwrap();
    assert!(unread.alerts.is_empty(), "{:?}", unread.alerts);
}

#[tokio::test]
async fn a_delivery_an_identical_unread_alert_took_queues_nothing_once_read() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("receiver").await;
    let agents = &fixture.agents;
    let plain = NewAlert {
        delivery: None,
        ..delivered("")
    };
    agents
        .queue_alert(&*fixture.daemon, &workspace.id, plain, false)
        .await
        .unwrap();
    let alert = delivered("overlap: space receiver");
    (agents.queue_alert(&*fixture.daemon, &workspace.id, alert.clone(), false))
        .await
        .unwrap();
    read_all(&fixture, &workspace).await;

    agents
        .queue_alert(&*fixture.daemon, &workspace.id, alert, false)
        .await
        .unwrap();

    let unread = agents.unread_messages(&workspace.id).await.unwrap();
    assert!(unread.alerts.is_empty(), "{:?}", unread.alerts);
}

#[tokio::test]
async fn another_delivery_of_the_same_text_is_queued_once_the_first_was_read() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("receiver").await;
    let agents = &fixture.agents;
    (agents.queue_alert(&*fixture.daemon, &workspace.id, delivered("first"), false))
        .await
        .unwrap();
    read_all(&fixture, &workspace).await;

    (agents.queue_alert(&*fixture.daemon, &workspace.id, delivered("second"), false))
        .await
        .unwrap();

    let unread = agents.unread_messages(&workspace.id).await.unwrap();
    assert_eq!(unread.alerts.len(), 1);
}

#[tokio::test]
async fn only_an_unread_alert_the_user_sent_makes_a_restore_theirs() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("asleep").await;
    let from_user =
        || async { super::user_alert_unread(&fixture.agents.store.state(), &workspace.id) };
    let shoals = NewAlert::shoal(AlertKind::Message, alerts::About::default(), "CI".into());
    (fixture.agents)
        .queue_alert(&*fixture.daemon, &workspace.id, shoals, false)
        .await
        .unwrap();
    assert!(!from_user().await, "Shoal's alert is not the user's");

    let users = |text: &str| NewAlert {
        sender: shoal_protocol::alerts::Sender::User,
        ..NewAlert::shoal(AlertKind::Message, alerts::About::default(), text.into())
    };
    (fixture.agents)
        .queue_alert(&*fixture.daemon, &workspace.id, users("Later"), false)
        .await
        .unwrap();
    assert!(
        !from_user().await,
        "the user's alert that waits wakes nothing"
    );
    let waking = users("Go on").waking(true);
    (fixture.agents)
        .queue_alert(&*fixture.daemon, &workspace.id, waking, false)
        .await
        .unwrap();
    assert!(from_user().await, "the user's waking alert waits unread");
}
