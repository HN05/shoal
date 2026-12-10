use std::time::Duration;

use shoal_daemon_base::callers::Caller;
use shoal_protocol::executions::TrackedAgent;

use super::{SleepFacts, command_gives, sleep_gives};
use crate::executions::ExecutionKind;
use crate::queue::state::{PauseState, RunningMeasured};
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
fn an_agent_gives_what_its_own_processes_hold() {
    assert_eq!(sleep_gives(&free_to_sleep(9 * GIB), 2 * GIB), Some(9 * GIB));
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

/// A command expected to use `expected`, which holds `using`.
fn command(expected: u64, using: u64, pause: PauseState) -> RunningMeasured {
    RunningMeasured {
        id: "command".into(),
        repository: "repo".into(),
        space: Some("space".into()),
        running_for: Duration::from_secs(60),
        active: Duration::from_secs(60),
        runs_for: None,
        using,
        expected,
        pause,
    }
}

#[test]
fn a_command_gives_what_it_holds_and_has_yet_to_use() {
    assert_eq!(
        command_gives(&command(8 * GIB, 2 * GIB, PauseState::Running)),
        Some(8 * GIB)
    );
    // Past its estimate, it gives what it holds.
    assert_eq!(
        command_gives(&command(GIB, 3 * GIB, PauseState::Running)),
        Some(3 * GIB)
    );
    // Paused, it gives what stays in RAM, once its reclaim showed that.
    let since = std::time::Instant::now();
    let paused = command(8 * GIB, GIB, PauseState::Paused { since });
    assert_eq!(command_gives(&paused), Some(GIB));
    let reclaiming = command(8 * GIB, 6 * GIB, PauseState::Reclaiming { since });
    assert_eq!(command_gives(&reclaiming), None);
}
