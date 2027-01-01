use std::time::Duration;

use super::acquired::{Fixture, POOL, permit};
use crate::time::UnixTime;
use shoal_protocol::alerts::AlertKind;

async fn sleep_with_leases(sleep: &str, asleep: Duration) -> Fixture {
    let fixture = Fixture::new(&format!("{POOL}[sleep]\n{sleep}\n")).await;
    let (execution, caller) = fixture.agent().await;
    fixture.acquire("permit", &caller).await;
    fixture.lease_simulator("sim", fixture.its_agent()).await;
    let since = UnixTime::now() - asleep;
    fixture.sleep_since(&execution, since).await;
    let manager = &fixture.manager;
    (manager.leases.stop_leases_of_long_sleepers(&**manager))
        .await
        .unwrap();
    fixture
}

async fn taken(fixture: &Fixture) -> (Vec<String>, bool) {
    let unread = fixture
        .manager
        .agents
        .unread_messages(&fixture.workspace.id);
    let unread = unread.await.unwrap();
    let taken = (unread.alerts.into_iter())
        .filter(|alert| alert.kind == AlertKind::LeaseTaken)
        .map(|alert| alert.message)
        .collect();
    (taken, unread.wakes)
}

#[tokio::test]
async fn an_agent_asleep_past_its_limit_loses_its_simulator_and_keeps_its_permit() {
    let fixture = sleep_with_leases("keep_leases_minutes = 30", Duration::from_secs(31 * 60)).await;

    assert_eq!(fixture.simulators().await, Vec::<String>::new());
    let agent = fixture.its_agent();
    assert_eq!(fixture.permits().await, [permit("permit", &agent)]);
    let (taken, wakes) = taken(&fixture).await;
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert!(taken[0].contains("after 30 minutes asleep"), "{}", taken[0]);
    assert!(!wakes);
}

#[tokio::test]
async fn no_minutes_kept_stops_the_running_leases_as_the_agent_sleeps() {
    let fixture = sleep_with_leases("keep_leases_minutes = 0", Duration::ZERO).await;

    assert_eq!(fixture.simulators().await, Vec::<String>::new());
}

#[tokio::test]
async fn an_agent_asleep_within_its_limit_keeps_its_simulator() {
    let fixture = sleep_with_leases("keep_leases_minutes = 30", Duration::from_secs(60)).await;

    assert_eq!(fixture.simulators().await, ["sim"]);
    assert_eq!(taken(&fixture).await.0, Vec::<String>::new());
}

async fn busy_request(priority: u8, from_space: bool) -> (Fixture, bool) {
    let fixture = Fixture::new("[resources.lock]\ncapacity = 1\n").await;
    let (execution, caller) = fixture.agent().await;
    fixture.acquire("asleep", &caller).await;
    fixture.sleep(&execution).await;
    let manager = &fixture.manager;
    let id = fixture.workspace.id.clone();
    let priority = shoal_protocol::priority::Priority::try_from(priority).unwrap();
    let given = manager.spaces.give_priority(&id, Some(priority));
    given.await.unwrap();
    let repository = fixture.workspace.repository_id().clone();
    let other = manager.create_workspace(&repository, "other".into(), None, None, None);
    let other = other.await.unwrap();
    let request = shoal_protocol::resources::ResourceRequest {
        pool: "lock".into(),
        name: "mine".into(),
        ..Default::default()
    };
    let caller = match from_space {
        true => crate::daemon::scope::Caller::of_space(other.id.clone()),
        false => crate::daemon::scope::Caller::root().clone(),
    };
    let selector = shoal_protocol::space_names::SpaceSelector::id(&other.id);
    let acquired = (manager.leases).acquire_resource(&**manager, &selector, request, &caller);
    let granted = matches!(
        acquired.await.unwrap(),
        crate::daemon::allocation::Allocation::Granted(_)
    );
    (fixture, granted)
}

#[tokio::test]
async fn a_busy_request_takes_an_asleep_agents_permit_of_no_higher_priority() {
    let (fixture, granted) = busy_request(50, true).await;

    assert!(granted);
    assert_eq!(fixture.permits().await, []);
    let (taken, _) = taken(&fixture).await;
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert!(taken[0].contains("given to space s2"), "{}", taken[0]);
}

#[tokio::test]
async fn an_asleep_agent_of_higher_priority_keeps_its_permit() {
    let (fixture, granted) = busy_request(100, true).await;

    assert!(!granted);
    let agent = fixture.its_agent();
    assert_eq!(fixture.permits().await, [permit("asleep", &agent)]);
}

#[tokio::test]
async fn the_users_request_takes_from_any_asleep_agent() {
    let (fixture, granted) = busy_request(100, false).await;

    assert!(granted);
    assert_eq!(fixture.permits().await, []);
}
