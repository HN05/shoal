use shoal_core::test_support::stalls::{HANG_LIMIT, guard_within};
use std::time::Duration;

use super::*;
use crate::callers::Caller;
use crate::resources::{LockMode, ResourceRequest};
use crate::stand_in::Fixture;
use shoal_protocol::acquirers::Acquirer;

const POOL: &str = "[resources.lock]\ncapacity = 4\n";

const KEEPS_30: &str = "[sleep]\nkeep_leases_minutes = 30\n";

fn sleep_lowest_first(fixture: &Fixture, spaces: &[&SpaceId]) {
    for space in spaces {
        fixture.sleep(space, UnixTime::now());
    }
    let normal = shoal_protocol::priority::Priority::NORMAL;
    let ranking: Vec<_> = spaces.iter().rev().map(|space| (*space, normal)).collect();
    fixture.rank(&ranking);
}

fn agent(space: &SpaceId) -> Acquirer {
    Acquirer::Agent {
        space_id: space.clone(),
    }
}

async fn acquire_permit(fixture: &Fixture, name: &str, space: &SpaceId) {
    let request = ResourceRequest {
        mode: None,
        kind: None,
        pool: "lock".into(),
        name: name.into(),
        resource: None,
        reason: None,
        queue: false,
    };
    let (caller, selector) = (Caller::of_space(space.clone()), fixture.selector());
    let acquired = (fixture.leases).acquire_resource(&fixture.daemon, &selector, request, &caller);
    assert!(matches!(
        acquired.await.unwrap(),
        crate::allocation::Allocation::Granted(_)
    ));
}

#[tokio::test]
async fn an_agent_asleep_past_its_limit_loses_its_simulator_and_keeps_its_permit() {
    let fixture = Fixture::new(POOL, KEEPS_30).await;
    let [overslept, napping] = [(); 2].map(|()| SpaceId::generate());
    fixture.lease_simulator("long", agent(&overslept)).await;
    acquire_permit(&fixture, "kept", &overslept).await;
    fixture.lease_simulator("short", agent(&napping)).await;
    let minutes = |n: u64| Duration::from_secs(n * 60);
    fixture.sleep(&overslept, UnixTime::now() - minutes(31));
    fixture.sleep(&napping, UnixTime::now() - minutes(29));

    (fixture.leases)
        .stop_leases_of_long_sleepers(&fixture.daemon)
        .await
        .unwrap();

    assert_eq!(fixture.simulators().await, ["short"]);
    let permits = fixture.leases.list_resources(&fixture.daemon, None).await;
    assert_eq!(permits.unwrap().len(), 1);
    let told = fixture.recorded.told.lock().unwrap().clone();
    assert_eq!(told.len(), 1);
    let (space, message) = &told[0];
    assert_eq!(space, &overslept);
    assert!(message.contains("30 minutes"), "{message}");
    assert!(
        message.contains("`shoal acquire sim --name long --space s1`"),
        "{message}"
    );
}

#[tokio::test]
async fn memory_pressure_stops_one_running_lease_of_the_lowest_ranked_sleeper() {
    let fixture = Fixture::new(POOL, "").await;
    let [lowest, higher] = [(); 2].map(|()| SpaceId::generate());
    fixture.lease_simulator("lowest", agent(&lowest)).await;
    fixture.lease_simulator("higher", agent(&higher)).await;
    sleep_lowest_first(&fixture, &[&lowest, &higher]);
    let stop = || {
        fixture
            .leases
            .stop_a_sleepers_running_lease(&fixture.daemon)
    };

    assert!(stop().await.unwrap());
    assert_eq!(fixture.simulators().await, ["higher"]);
    assert!(stop().await.unwrap());
    assert!(!stop().await.unwrap());
    let told = fixture.recorded.told.lock().unwrap().clone();
    assert!(told[0].1.contains("to free memory"), "{}", told[0].1);
}

async fn request_lock(fixture: &Fixture, name: &str, mode: Option<LockMode>) -> bool {
    let request = ResourceRequest {
        mode,
        kind: None,
        pool: "lock".into(),
        name: name.into(),
        resource: None,
        reason: None,
        queue: false,
    };
    let selector = fixture.selector();
    let acquired =
        (fixture.leases).acquire_resource(&fixture.daemon, &selector, request, Caller::root());
    matches!(
        acquired.await.unwrap(),
        crate::allocation::Allocation::Granted(_)
    )
}

async fn holders(fixture: &Fixture) -> Vec<(String, Acquirer)> {
    let leases = fixture.leases.list_resources(&fixture.daemon, None).await;
    let mut holders: Vec<_> = (leases.unwrap().into_iter())
        .map(|lease| (lease.name, lease.acquirer))
        .collect();
    holders.sort_by(|a, b| a.0.cmp(&b.0));
    holders
}

async fn agent_lock(fixture: &Fixture, name: &str, space: &SpaceId, mode: Option<LockMode>) {
    let request = ResourceRequest {
        mode,
        kind: None,
        pool: "lock".into(),
        name: name.into(),
        resource: None,
        reason: None,
        queue: false,
    };
    let (caller, selector) = (Caller::of_space(space.clone()), fixture.selector());
    let acquired = (fixture.leases).acquire_resource(&fixture.daemon, &selector, request, &caller);
    assert!(matches!(
        acquired.await.unwrap(),
        crate::allocation::Allocation::Granted(_)
    ));
}

#[tokio::test]
async fn a_busy_request_takes_the_lowest_ranked_asleep_agents_permit() {
    let fixture = Fixture::new("[resources.lock]\ncapacity = 2\n", "").await;
    let [lowest, higher] = [(); 2].map(|()| SpaceId::generate());
    acquire_permit(&fixture, "higher", &higher).await;
    acquire_permit(&fixture, "lowest", &lowest).await;
    sleep_lowest_first(&fixture, &[&lowest, &higher]);

    assert!(request_lock(&fixture, "mine", None).await);

    let higher = permit_of("higher", agent(&higher));
    assert_eq!(
        holders(&fixture).await,
        [higher, permit_of("mine", Acquirer::User)]
    );
    let told = fixture.recorded.told.lock().unwrap().clone();
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0, lowest);
    assert!(told[0].1.contains("given to space s1"), "{}", told[0].1);
}

#[tokio::test]
async fn a_busy_request_leaves_a_running_agents_permit() {
    let fixture = Fixture::new("[resources.lock]\ncapacity = 1\n", "").await;
    let running = SpaceId::generate();
    acquire_permit(&fixture, "held", &running).await;

    assert!(!request_lock(&fixture, "mine", None).await);
    assert_eq!(
        holders(&fixture).await,
        [permit_of("held", agent(&running))]
    );
}

#[tokio::test]
async fn a_writer_takes_readers_leases_only_when_every_reader_sleeps() {
    let pool = "[resources.lock]\nkind = \"rwlock\"\ncapacity = 1\n";
    let fixture = Fixture::new(pool, "").await;
    let [asleep, running] = [(); 2].map(|()| SpaceId::generate());
    let read = Some(LockMode::Read);
    agent_lock(&fixture, "asleep", &asleep, read).await;
    agent_lock(&fixture, "running", &running, read).await;
    fixture.sleep(&asleep, UnixTime::now());

    assert!(!request_lock(&fixture, "writer", Some(LockMode::Write)).await);
    assert_eq!(holders(&fixture).await.len(), 2);

    fixture.sleep(&running, UnixTime::now());
    assert!(request_lock(&fixture, "writer", Some(LockMode::Write)).await);
    assert_eq!(
        holders(&fixture).await,
        [permit_of("writer", Acquirer::User)]
    );
}

fn permit_of(name: &str, acquirer: Acquirer) -> (String, Acquirer) {
    (name.to_owned(), acquirer)
}

#[tokio::test]
async fn a_release_for_a_request_holding_the_simulators_lock_never_waits_on_it() {
    let fixture = Fixture::new(POOL, "").await;
    let asleep = SpaceId::generate();
    let booting = shoal_protocol::sim::SimulatorState::Booting;
    fixture
        .record_simulator("booting", agent(&asleep), booting)
        .await;
    fixture.sleep(&asleep, UnixTime::now());
    let held = fixture.leases.list_simulators(None);
    let freeing = vec![held.into_iter().filter_map(Acquired::simulator).collect()];
    let _lock = fixture.leases.gates.lock_simulators().await;

    let given = (fixture.leases).give_to_request(
        &fixture.daemon,
        (&fixture.workspace.id, fixture.workspace.number),
        Caller::root(),
        freeing,
        Device::ForRequest,
    );
    // A generous guard against a hang, never the behaviour asserted.
    guard_within(
        2 * HANG_LIMIT,
        "the release, which would wait on the lock its request holds",
        given,
    )
    .await;
}

#[tokio::test]
async fn an_asleep_agent_keeps_its_permit_and_its_simulator_until_its_limit() {
    let fixture = Fixture::new(POOL, KEEPS_30).await;
    let space = fixture.workspace.id.clone();
    acquire_permit(&fixture, "permit", &space).await;
    fixture.lease_simulator("sim", agent(&space)).await;
    let kept = || fixture.leases.kept_by(&fixture.daemon, &space);
    assert_eq!(kept().await.unwrap(), []);

    let keeps = Duration::from_secs(30 * 60);
    let since = UnixTime::now();
    fixture.sleep(&space, since);

    let mut kept = kept().await.unwrap();
    kept.sort_by_key(|kept| kept.kind.to_string());
    let lease = |kind, name: &str, until| KeptLease {
        kind,
        name: Some(name.into()),
        until,
    };
    assert_eq!(
        kept,
        [
            lease(KeptKind::Resource, "lock", None),
            lease(KeptKind::Simulator, "sim", Some(since + keeps)),
        ]
    );
}

#[tokio::test]
async fn an_agent_that_woke_since_its_leases_were_chosen_keeps_them() {
    let fixture = Fixture::new(POOL, "").await;
    let space = SpaceId::generate();
    fixture.lease_simulator("sim", agent(&space)).await;
    acquire_permit(&fixture, "permit", &space).await;
    let chosen = UnixTime::now() - Duration::from_secs(60);
    let release = || async {
        let mut released = Vec::new();
        for lease in fixture.leases.acquired_leases().await.unwrap() {
            let given = (fixture.leases).release_acquired_lease(
                &fixture.daemon,
                &lease,
                Some(chosen),
                Device::ShutDown,
            );
            if given.await.is_some() {
                released.push(lease.held.to_string());
            }
        }
        released.sort();
        released
    };
    let permits = || async {
        let leases = fixture.leases.list_resources(&fixture.daemon, None).await;
        leases.unwrap().len()
    };

    assert!(release().await.is_empty());
    fixture.sleep(&space, UnixTime::now());
    assert!(release().await.is_empty());
    assert_eq!(fixture.simulators().await, ["sim"]);
    assert_eq!(permits().await, 1);
    fixture.sleep(&space, chosen);
    assert_eq!(
        release().await,
        ["resource lease lock/permit", "simulator lease sim"]
    );
    assert!(fixture.simulators().await.is_empty());
    assert_eq!(permits().await, 0);
}

#[tokio::test]
async fn a_permit_whose_release_hook_ran_goes_although_its_agent_woke_meanwhile() {
    let fixture = Fixture::new(POOL, "").await;
    let space = SpaceId::generate();
    acquire_permit(&fixture, "permit", &space).await;
    let chosen = UnixTime::now() - Duration::from_secs(60);
    fixture.sleep(&space, chosen);
    let hook = crate::stand_in::StandInHook {
        executable: "release.sh".into(),
        fails: false,
        wakes: Some(space.clone()),
    };
    (fixture.recorded.hooks.lock().unwrap())
        .insert(crate::hooks::HookKind::PreResourceRelease, hook);
    let lease = fixture.leases.acquired_leases().await.unwrap().remove(0);

    let released = (fixture.leases).release_acquired_lease(
        &fixture.daemon,
        &lease,
        Some(chosen),
        Device::ShutDown,
    );

    assert!(released.await.is_some());
    assert_eq!(fixture.recorded.hooks_run.lock().unwrap().len(), 1);
    let permits = fixture.leases.list_resources(&fixture.daemon, None).await;
    assert!(permits.unwrap().is_empty());
}
