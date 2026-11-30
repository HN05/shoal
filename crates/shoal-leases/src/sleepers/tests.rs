use super::*;
use crate::stand_in::Fixture;

/// The spaces of `sleepers`, in order.
fn spaces(sleepers: Vec<Sleeper>) -> Vec<SpaceId> {
    sleepers.into_iter().map(|sleeper| sleeper.space).collect()
}

/// Three spaces whose agents sleep, ranked in the agent queue urgent,
/// normal and low, with the fixture's workspace, the requester, at normal
/// after them.
fn three_asleep(fixture: &Fixture) -> [SpaceId; 3] {
    let [urgent, normal, low] = [(); 3].map(|()| SpaceId::generate());
    for space in [&urgent, &normal, &low] {
        fixture.sleep(space, UnixTime::now());
    }
    let requester = &fixture.workspace.id;
    fixture.rank(&[
        (&urgent, Priority::URGENT),
        (&normal, Priority::NORMAL),
        (requester, Priority::NORMAL),
        (&low, Priority::LOW),
    ]);
    [urgent, normal, low]
}

/// Without a requester, every asleep agent yields, the lowest-ranked first.
#[tokio::test]
async fn every_sleeper_yields_lowest_ranked_first_without_a_requester() {
    let fixture = Fixture::new("", "").await;
    let [urgent, normal, low] = three_asleep(&fixture);

    let sleepers = fixture.leases.sleepers(&fixture.daemon, None).await;

    assert_eq!(spaces(sleepers.unwrap()), [low, normal, urgent]);
}

/// With a requester, a sleeper of higher priority keeps its leases, and
/// one of equal or lower priority yields, the lowest-ranked first.
#[tokio::test]
async fn only_sleepers_no_higher_than_the_requester_yield() {
    let fixture = Fixture::new("", "").await;
    let [_urgent, normal, low] = three_asleep(&fixture);
    let requester = fixture.workspace.id.clone();

    let sleepers = (fixture.leases).sleepers(&fixture.daemon, Some(&requester));

    assert_eq!(spaces(sleepers.await.unwrap()), [low, normal]);
}

/// An asleep agent whose space was removed meanwhile keeps nothing.
#[tokio::test]
async fn the_agent_of_a_removed_space_is_skipped() {
    let fixture = Fixture::new("", "").await;
    let [removed, kept] = [(); 2].map(|()| SpaceId::generate());
    fixture.sleep(&kept, UnixTime::now());
    (fixture.recorded.asleep.lock().unwrap()).insert(removed, UnixTime::now());

    let sleepers = fixture.leases.sleepers(&fixture.daemon, None).await;

    assert_eq!(spaces(sleepers.unwrap()), [kept]);
}

/// A sleeper keeps its running leases as long as its space's
/// `[sleep] keep_leases_minutes` says, from when it fell asleep.
#[tokio::test]
async fn a_sleeper_keeps_its_running_leases_as_its_settings_say() {
    let fixture = Fixture::new("", "[sleep]\nkeep_leases_minutes = 45\n").await;
    let space = SpaceId::generate();
    let since = UnixTime::now();
    fixture.sleep(&space, since);

    let sleepers = fixture.leases.sleepers(&fixture.daemon, None).await;

    let keeps_running = Duration::from_secs(45 * 60);
    let expected = Sleeper {
        space,
        since,
        keeps_running,
    };
    assert_eq!(sleepers.unwrap(), [expected]);
}
