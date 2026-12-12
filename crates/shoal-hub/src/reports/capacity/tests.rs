use shoal_protocol::{
    model::Repository,
    placement::snapshot::{Demand, Registered, SEED_DELAY_STEP},
};

use crate::{
    daemon::SeedProgress,
    stand_in::{self, StandIn},
};

use super::*;

/// A capacity whose one repository kept the machine busy for `seconds`.
fn busy(seconds: u64) -> Capacity {
    let demand = Demand {
        busy_seconds: seconds,
        heavy_waiting: 0,
    };
    Capacity {
        repositories: vec![Registered {
            origin: "example.com/owner/repo".into(),
            launches: Default::default(),
            demand,
            seed_delay: None,
        }],
        ..Capacity::default()
    }
}

#[test]
fn a_report_goes_once_a_repository_s_busy_time_moves_by_a_step() {
    let step = BUSY_STEP.as_secs();
    assert!(!moved(&busy(step), &busy(2 * step - 1)));
    assert!(moved(&busy(step), &busy(2 * step)));
}

/// A capacity whose one repository's seed is `seconds` from current, none
/// where it cannot tell.
fn seeded(seconds: Option<u64>) -> Capacity {
    let mut capacity = busy(0);
    capacity.repositories[0].seed_delay =
        seconds.map(|seconds| SeedDelay::new(Duration::from_secs(seconds)));
    capacity
}

#[test]
fn a_report_goes_once_a_seed_delay_moves_by_a_step() {
    let step = SEED_DELAY_STEP.as_secs();
    assert!(!moved(&seeded(Some(2 * step - 1)), &seeded(Some(step))));
    assert!(moved(&seeded(Some(step)), &seeded(Some(step - 1))));
    assert!(moved(&seeded(Some(0)), &seeded(None)));
}

#[test]
fn a_report_goes_at_once_as_memory_turns_unhealthy_within_a_memory_step() {
    let roomy = Capacity {
        heavy_free: 1,
        light_free: true,
        memory_free: Some(MEMORY_STEP + 1),
        ..Capacity::default()
    };
    let held = Capacity {
        heavy_free: 0,
        light_free: false,
        memory_free: Some(MEMORY_STEP),
        ..Capacity::default()
    };
    assert!(moved(&roomy, &held));
    assert!(moved(&held, &roomy));
}

/// A measurement of `capacity`, or of none when it failed.
fn measured(capacity: Result<Capacity>) -> Measurement {
    Measurement {
        capacity,
        medians: None,
    }
}

#[test]
fn a_failed_measurement_says_why_until_the_machine_has_a_capacity() {
    let mut current = Measured::default();
    let failed = || measured(Err(anyhow::anyhow!("the queue is unreadable")));
    assert!(current.take(failed()));
    let unmeasured = current.unmeasured.clone().unwrap();
    assert_eq!(unmeasured.failed, Unreportable::Measure);
    assert_eq!(unmeasured.error, "the queue is unreadable");
    assert!(!current.take(failed()));
    assert!(current.take(measured(Ok(busy(0)))));
    assert_eq!(current.unmeasured, None);
    // The capacity it measured before still places it.
    assert!(!current.take(failed()));
    assert_eq!(current.unmeasured, None);
}

/// A burst of agents starting or ending here makes one measurement once it
/// settles, before the regular one.
#[tokio::test(start_paused = true)]
async fn agents_starting_or_ending_measure_once_they_settle() {
    let root = tempfile::tempdir().unwrap();
    let hub = crate::stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let (agents, watched) = watch::channel(0);
    let (counted, mut measured) = watch::channel(0);
    let daemon = crate::stand_in::StandIn::default().measuring(watched, counted);
    let (sender, _receiver) = watch::channel(Measured::default());
    let started = tokio::time::Instant::now();
    let measuring = tokio::spawn(async move { hub.keep_measuring(&daemon, sender).await });
    measured.wait_for(|count| *count == 1).await.unwrap();
    for _ in 0..3 {
        agents.send_modify(|changes| *changes += 1);
    }
    measured.wait_for(|count| *count == 2).await.unwrap();
    assert!(started.elapsed() < MEASURE_EVERY, "{:?}", started.elapsed());
    tokio::time::sleep(2 * AGENTS_SETTLE).await;
    assert_eq!(*measured.borrow(), 2);
    measuring.abort();
}

/// The repository `id` cloned from `url`.
fn cloned(id: &str, url: &str) -> stand_in::Registered {
    stand_in::Registered {
        repository: Repository {
            id: id.into(),
            number: 1.into(),
            path: format!("/repositories/{id}/.checkout").into(),
            source: url.into(),
            last_used: 0,
            name: Some(id.into()),
            workspaces_dir: format!("/repositories/{id}").into(),
            contribution: false,
            shared_url: None,
        },
        local_config: None,
    }
}

#[tokio::test]
async fn a_machine_reports_the_shortest_seed_delay_of_each_origin_it_can_tell() {
    let root = tempfile::tempdir().unwrap();
    let hub = stand_in::hub(&root, shoal_core::config::Config::default()).await;
    let app = "https://example.com/owner/app.git";
    let site = "https://example.com/owner/site.git";
    let daemon = StandIn::registering(vec![
        cloned("app", app),
        cloned("app-again", app),
        cloned("site", site),
    ]);
    daemon.seed_stands(&"app".into(), SeedProgress::Failed);
    daemon.seed_stands(&"app-again".into(), SeedProgress::Current);
    // No run of the site's seed build tells how long it takes.
    daemon.seed_stands(&"site".into(), SeedProgress::Behind);
    let delays = (hub.seed_delays_by_origin(&daemon, &mut Origins::default()))
        .await
        .unwrap();
    let origin = shoal_protocol::repository::url_key;
    let expected = BTreeMap::from([(origin(app), SeedDelay::new(Duration::ZERO))]);
    assert_eq!(delays, expected);
}
