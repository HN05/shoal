use super::*;

fn read(bytes: u64, at: Instant) -> ContainerReading {
    ContainerReading::Read { bytes, at }
}

#[test]
fn running_seed_containers_count_together_until_each_is_gone() {
    let now = Instant::now();
    let seeds = Seeds::default();
    let first = SeedKey::new(&"r1".into(), "target");
    let second = SeedKey::new(&"r2".into(), "target");
    seeds.record_container(&first, read(300, now));
    seeds.record_container(&second, read(200, now));
    seeds.record_container(&first, read(400, now));
    assert_eq!(seeds.container_memory(now), Some(600));
    seeds.forget_container(&first);
    assert_eq!(seeds.container_memory(now), Some(200));
}

#[test]
fn an_unread_or_stale_container_leaves_the_work_unread() {
    let now = Instant::now() + 2 * STALE_READING;
    assert_eq!(total_memory([&read(1, now)], now), Some(1));
    assert_eq!(
        total_memory([&read(1, now), &ContainerReading::Unread], now),
        None
    );
    let stale = read(1, now - STALE_READING - Duration::from_secs(1));
    assert_eq!(total_memory([&stale], now), None);
    assert_eq!(total_memory(std::iter::empty(), now), Some(0));
}

#[test]
fn the_seeds_whose_container_is_unread_or_stale_are_named() {
    let seeds = Seeds::default();
    let now = Instant::now() + 2 * STALE_READING;
    let key = |repository: &str| SeedKey::new(&repository.into(), "target");
    seeds.record_container(&key("fresh"), read(1, now));
    seeds.record_container(&key("unread"), ContainerReading::Unread);
    let stale = read(1, now - STALE_READING - Duration::from_secs(1));
    seeds.record_container(&key("stale"), stale);
    // Another cache's container of a repository names it once.
    seeds.record_container(
        &SeedKey::new(&"stale".into(), "node"),
        ContainerReading::Unread,
    );
    let unread = seeds.unread_containers(now);
    let mut unread: Vec<&str> = unread.iter().map(RepositoryId::as_str).collect();
    unread.sort_unstable();
    assert_eq!(unread, ["stale", "unread"]);
}

#[tokio::test]
async fn a_pause_cancels_its_repository_s_slots_until_it_ends_and_reaches_new_ones() {
    let fixture = crate::stand_in::Fixture::new().await;
    let repositories = &fixture.repositories;
    let key = |repository: &str, cache: &str| SeedKey::new(&repository.into(), cache);
    let cancelled = |slot: &SeedSlot| *slot.cancelled().borrow();
    let before = repositories.seeds.slot(&key("r1", "target"));
    let other = repositories.seeds.slot(&key("r2", "target"));
    let pause = repositories.pause_seed_build(&"r1".into()).await;
    let during = repositories.seeds.slot(&key("r1", "node"));
    assert!(cancelled(&before) && cancelled(&during));
    assert!(!cancelled(&other), "another repository's seed builds on");
    drop(pause);
    assert!(!cancelled(&before) && !cancelled(&during));
}
