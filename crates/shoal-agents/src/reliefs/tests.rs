use shoal_schedule::{
    headroom::{Headroom, Room},
    pressure::{Assessment, Evidence, Pressure, Shortage},
};

use super::*;
use crate::{memory_pressure::Sampled, process::load::Memory};

fn judged(host: Shortage, work: Option<Shortage>) -> Assessment {
    Assessment {
        at: Instant::now(),
        host,
        work,
        pressure: Pressure::Calm,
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
        overlap: None,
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
        agents.acted(acting, outcome).await;
    }
    assert_eq!(frees(), Some(75));
    assert_eq!(agents.frees_within(Action::Stop, 100, minute), None);
    // A daemon that starts later reads them, unless the RAM changed.
    agents.host.set_memory(Memory {
        total: 64 << 30,
        available: 64 << 30,
    });
    assert_eq!(frees(), None);
}
