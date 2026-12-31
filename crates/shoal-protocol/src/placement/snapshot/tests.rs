use super::{AgentStart, Capacity, Demand, Exclusive, Lifetime, Registered, Request};
use crate::repository::OriginKey;

fn serving(repositories: &[(&str, Demand)]) -> Capacity {
    Capacity {
        repositories: (repositories.iter())
            .map(|(origin, demand)| Registered {
                origin: OriginKey::of(origin),
                demand: *demand,
                ..Registered::default()
            })
            .collect(),
        ..Capacity::default()
    }
}

#[test]
fn a_machine_alone_serves_the_repositories_no_other_has_with_their_demand() {
    let busy = |busy_seconds, heavy_waiting| Demand {
        busy_seconds,
        heavy_waiting,
    };
    let none = Demand::default();
    let mac = serving(&[
        ("app", busy(600, 1)),
        ("lib", busy(60, 0)),
        ("tool", busy(5, 2)),
    ]);
    let others = [serving(&[("lib", none)]), serving(&[("web", none)])];
    let exclusive = Exclusive::among(&mac, &others);
    assert_eq!(
        exclusive.repositories,
        [OriginKey::of("app"), OriginKey::of("tool")]
    );
    assert_eq!(exclusive.demand, busy(605, 3));
}

fn job() -> Request {
    Request {
        origin: Some(OriginKey::of("example.com/owner/repo")),
        base: None,
        agent: None,
        lifetime: Lifetime::Disposable,
        caller: "laptop".into(),
        parent: None,
        skipped: Vec::new(),
        origin_elsewhere: false,
        caller_only: Vec::new(),
        holding: Vec::new(),
    }
}

#[test]
fn an_agent_start_that_names_nothing_differs_from_a_job() {
    let start = Request {
        agent: Some(AgentStart::default()),
        ..job()
    };
    let written = serde_json::to_value(&start).unwrap();
    assert_eq!(written["agent"], serde_json::json!({}));
    assert_eq!(serde_json::from_value::<Request>(written).unwrap(), start);
    let written = serde_json::to_value(job()).unwrap();
    assert_eq!(written.get("agent"), None);
    assert_eq!(serde_json::from_value::<Request>(written).unwrap(), job());
}

mod seed_delays {
    use std::time::Duration;

    use shoal_time::UnixTime;

    use super::super::{SeedDelay, SeedProgress};

    const BUILD: Duration = Duration::from_secs(600);

    fn now() -> UnixTime {
        UnixTime::from_seconds(10_000)
    }

    fn seconds(seconds: u64) -> Option<SeedDelay> {
        Some(SeedDelay::new(Duration::from_secs(seconds)))
    }

    #[test]
    fn a_current_seed_keeps_nothing_waiting_whatever_its_builds_take() {
        assert_eq!(SeedProgress::Current.delay(None, now()), seconds(0));
    }

    #[test]
    fn a_seed_behind_keeps_work_waiting_for_a_whole_build() {
        assert_eq!(SeedProgress::Behind.delay(Some(BUILD), now()), seconds(600));
        assert_eq!(SeedProgress::Behind.delay(None, now()), None);
    }

    #[test]
    fn a_building_seed_keeps_work_waiting_for_the_rest_of_its_build() {
        let since = now() - Duration::from_secs(450);
        let building = SeedProgress::Building { since };
        assert_eq!(building.delay(Some(BUILD), now()), seconds(150));
        let overdue = SeedProgress::Building {
            since: now() - Duration::from_secs(900),
        };
        assert_eq!(overdue.delay(Some(BUILD), now()), seconds(0));
        assert_eq!(building.delay(None, now()), None);
    }

    #[test]
    fn a_failed_seed_tells_no_delay() {
        assert_eq!(SeedProgress::Failed.delay(Some(BUILD), now()), None);
    }
}
