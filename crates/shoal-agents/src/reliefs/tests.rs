use shoal_schedule::{
    headroom::{Headroom, Room},
    pressure::{Cause, Evidence, Missing, Pressure},
};

use super::*;
use crate::memory_pressure::Sampled;

fn judged(host: Shortage, work: Option<Shortage>) -> Assessment {
    Assessment {
        at: Instant::now(),
        host,
        work,
        pressure: Pressure::Calm,
    }
}

#[test]
fn a_missing_reading_tells_nothing_unless_the_other_side_is_short() {
    let short = Shortage::Short(Evidence::InUse);
    let ample = Shortage::Ample(Cause::Unexplained);
    let unknown = Shortage::Unknown(Missing::Work);
    let cases = [
        (ample, None, Some(false)),
        (ample, Some(ample), Some(false)),
        (ample, Some(short), Some(true)),
        (short, Some(unknown), Some(true)),
        (ample, Some(unknown), None),
        (unknown, None, None),
    ];
    for (host, work, expected) in cases {
        assert_eq!(is_short(&judged(host, work)), expected, "{host:?} {work:?}");
    }
}

#[tokio::test]
async fn nobody_plans_on_memory_before_enough_actions_freed_some() {
    let fixture = crate::stand_in::Fixture::new().await;
    let agents = &fixture.agents;
    let minute = Duration::from_secs(60);
    let frees = || agents.frees_within(Action::Pause, 100, minute);
    assert_eq!(agents.acting(Action::Pause), None, "nothing judged memory");
    agents.memory_judged.publish(Some(Sampled {
        judged: judged(Shortage::Short(Evidence::InUse), None),
        headroom: Headroom {
            at: Instant::now(),
            host: Room::Unread,
            work: Room::Unread,
        },
    }));
    for _ in 0..3 {
        assert_eq!(frees(), None);
        let acting = agents.acting(Action::Pause).unwrap();
        let outcome = Outcome {
            held: 200,
            freed: 150,
            took: Duration::from_secs(1),
            finished: true,
        };
        agents.acted(acting, outcome);
    }
    assert_eq!(frees(), Some(75));
    assert_eq!(agents.frees_within(Action::Stop, 100, minute), None);
}
