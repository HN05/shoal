use std::time::Duration;

use shoal_daemon_base::callers::Caller;
use shoal_protocol::executions::TrackedAgent;

use super::{SleepFacts, sleep_gives};
use crate::executions::ExecutionKind;
use crate::stand_in::Fixture;

/// Track an agent in the fixture's workspace `space`.
async fn track(fixture: &Fixture, space: &crate::model::Workspace) {
    let daemon = &*fixture.daemon;
    let execution = (fixture.agents)
        .begin_execution(
            daemon,
            space.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let agent = TrackedAgent::named("claude");
    (fixture.agents)
        .track_agent(
            daemon,
            &execution.plan.id,
            &agent,
            &space.id,
            &space.name,
            true,
            Duration::ZERO,
        )
        .await;
    std::mem::forget(execution);
}

/// A space whose usage counts a second agent gives nothing by one's
/// sleep, which frees only that one's memory.
#[tokio::test]
async fn the_agents_running_in_a_space_count_apart_from_other_spaces() {
    let fixture = Fixture::new().await;
    let shared = fixture.workspace("shared").await;
    let alone = fixture.workspace("alone").await;
    track(&fixture, &shared).await;
    track(&fixture, &shared).await;
    track(&fixture, &alone).await;
    assert_eq!(fixture.agents.agents_running_in(&shared.id).await, 2);
    assert_eq!(fixture.agents.agents_running_in(&alone.id).await, 1);
}

const GIB: u64 = 1 << 30;

/// An idle agent free to sleep, whose sleep frees `freed`.
fn free_to_sleep(freed: u64) -> SleepFacts {
    SleepFacts {
        holds_slot: true,
        freed: Some(freed),
        ..SleepFacts::default()
    }
}

#[test]
fn an_agent_gives_at_most_what_admission_counts_it_at() {
    // A hook-started server beside it shows in its space's usage.
    assert_eq!(sleep_gives(&free_to_sleep(9 * GIB), 2 * GIB), Some(2 * GIB));
    assert_eq!(sleep_gives(&free_to_sleep(GIB), 2 * GIB), Some(GIB));
}

#[test]
fn a_warming_agent_also_releases_its_start_where_it_holds_a_slot() {
    let warming = SleepFacts {
        warming: true,
        ..free_to_sleep(GIB)
    };
    assert_eq!(sleep_gives(&warming, 2 * GIB), Some(3 * GIB));
    let done = SleepFacts {
        holds_slot: false,
        ..warming
    };
    assert_eq!(sleep_gives(&done, 2 * GIB), Some(GIB));
}

#[test]
fn an_agent_that_keeps_running_gives_nothing() {
    let kept = [
        SleepFacts {
            light: true,
            ..free_to_sleep(GIB)
        },
        SleepFacts {
            settling: true,
            ..free_to_sleep(GIB)
        },
        SleepFacts {
            below: true,
            ..free_to_sleep(GIB)
        },
        SleepFacts {
            beside: true,
            ..free_to_sleep(GIB)
        },
        SleepFacts {
            engaged: true,
            ..free_to_sleep(GIB)
        },
        SleepFacts {
            freed: None,
            ..free_to_sleep(GIB)
        },
    ];
    for facts in kept {
        assert_eq!(sleep_gives(&facts, 2 * GIB), None, "{facts:?}");
    }
}
