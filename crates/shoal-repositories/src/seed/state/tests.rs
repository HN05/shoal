use super::*;

fn read(bytes: u64, at: Instant) -> ContainerReading {
    ContainerReading::Read { bytes, at }
}

#[test]
fn running_seed_containers_count_together_until_each_is_gone() {
    let now = Instant::now();
    let seeds = Seeds::default();
    let (first, second) = (
        RepositoryId::from("r1".to_owned()),
        RepositoryId::from("r2".to_owned()),
    );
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
    seeds.record_container(&"fresh".into(), read(1, now));
    seeds.record_container(&"unread".into(), ContainerReading::Unread);
    let stale = read(1, now - STALE_READING - Duration::from_secs(1));
    seeds.record_container(&"stale".into(), stale);
    let unread = seeds.unread_containers(now);
    let mut unread: Vec<&str> = unread.iter().map(RepositoryId::as_str).collect();
    unread.sort_unstable();
    assert_eq!(unread, ["stale", "unread"]);
}
