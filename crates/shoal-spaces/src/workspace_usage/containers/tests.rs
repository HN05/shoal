use std::time::Duration;

use super::*;
use crate::workspace_usage::SAMPLE_INTERVAL;

fn usage(memory_bytes: u64) -> ContainerUsage {
    ContainerUsage {
        cpu_percent: 10.0,
        memory_bytes,
        outlasting_bytes: 0,
    }
}

fn read(spaces: &[(&str, Result<u64, &str>)]) -> ContainerReadings {
    Ok((spaces.iter())
        .map(|(space, read)| {
            let read = (*read)
                .map(usage)
                .map_err(|error| anyhow::anyhow!("{error}"));
            (SpaceId::from(*space), read)
        })
        .collect())
}

fn held(containers: &Containers, space: &str, now: Instant) -> Option<u64> {
    let reading = containers.get(&SpaceId::from(space))?;
    reading.usable(now).map(|usage| usage.memory_bytes)
}

#[tokio::test(start_paused = true)]
async fn a_runtime_that_does_not_answer_keeps_each_latest_read_until_it_is_stale() {
    let start = Instant::now();
    let mut containers = Containers::default();
    containers.follow(read(&[("a", Ok(100)), ("b", Ok(200))]), start);
    let later = start + SAMPLE_INTERVAL;
    let missed = containers.follow(Err(anyhow::anyhow!("timed out")), later);
    assert!(
        matches!(&missed[..], [MissedReading::Runtime(error)] if error == "timed out"),
        "{missed:?}"
    );
    assert_eq!(
        containers.get(&"a".into()),
        Some(&ContainerReading::Stale {
            usage: usage(100),
            read_at: start
        })
    );
    assert_eq!(held(&containers, "b", later), Some(200));
    assert!(containers.complete(later));
    assert!(!containers.measured(&"a".into()));

    let stale = start + STALE + Duration::from_secs(1);
    containers.follow(Err(anyhow::anyhow!("timed out")), stale);
    assert_eq!(held(&containers, "a", stale), None);
    assert!(!containers.complete(stale));
}

#[tokio::test(start_paused = true)]
async fn a_space_that_cannot_be_read_keeps_its_latest_read_beside_the_others() {
    let start = Instant::now();
    let mut containers = Containers::default();
    containers.follow(read(&[("a", Ok(100)), ("b", Ok(200))]), start);
    let later = start + SAMPLE_INTERVAL;
    let missed = containers.follow(read(&[("a", Err("cgroup is gone")), ("b", Ok(250))]), later);
    assert!(
        matches!(&missed[..], [MissedReading::Workspace(space, _)] if space.as_str() == "a"),
        "{missed:?}"
    );
    assert_eq!(held(&containers, "a", later), Some(100));
    assert_eq!(held(&containers, "b", later), Some(250));
    assert!(!containers.measured(&"a".into()));
    assert!(containers.measured(&"b".into()));
}

#[tokio::test(start_paused = true)]
async fn containers_never_read_are_unread_rather_than_empty() {
    let start = Instant::now();
    let mut containers = Containers::default();
    containers.follow(read(&[("a", Err("no such project"))]), start);
    assert_eq!(containers.get(&"a".into()), Some(&ContainerReading::Unread));
    assert!(!containers.complete(start));
    let mut never = Containers::default();
    never.follow(Err(anyhow::anyhow!("timed out")), start);
    assert!(
        !never.complete(start),
        "nothing listed which spaces have some"
    );
}

#[tokio::test(start_paused = true)]
async fn a_measured_zero_is_a_reading() {
    let start = Instant::now();
    let mut containers = Containers::default();
    containers.follow(read(&[("a", Ok(0))]), start);
    assert_eq!(held(&containers, "a", start), Some(0));
    assert!(containers.complete(start));
    assert!(containers.measured(&"a".into()));
}

#[tokio::test(start_paused = true)]
async fn a_space_the_runtime_no_longer_lists_has_no_containers() {
    let start = Instant::now();
    let mut containers = Containers::default();
    containers.follow(read(&[("a", Ok(100))]), start);
    containers.follow(Err(anyhow::anyhow!("timed out")), start + SAMPLE_INTERVAL);
    let answered = start + 2 * SAMPLE_INTERVAL;
    assert!(containers.follow(read(&[]), answered).is_empty());
    assert_eq!(containers.get(&"a".into()), None);
    assert!(containers.measured(&"a".into()));
    assert!(containers.complete(answered));
}

#[tokio::test(start_paused = true)]
async fn a_read_after_a_gap_measures_again() {
    let start = Instant::now();
    let mut containers = Containers::default();
    containers.follow(read(&[("a", Ok(100))]), start);
    let stale = start + STALE + SAMPLE_INTERVAL;
    containers.follow(Err(anyhow::anyhow!("timed out")), stale);
    assert!(!containers.complete(stale));
    let recovered = stale + SAMPLE_INTERVAL;
    containers.follow(read(&[("a", Ok(300))]), recovered);
    assert_eq!(held(&containers, "a", recovered), Some(300));
    assert!(containers.complete(recovered));
    assert!(containers.measured(&"a".into()));
}
