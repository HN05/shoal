use std::time::Duration;

use shoal_daemon_base::callers::Caller;
use shoal_protocol::executions::TrackedAgent;

use super::{CommandGiver, SHOWS_SIZE, SleepFacts, command_gives, sleep_gives};
use crate::executions::ExecutionKind;
use crate::queue::state::{PauseState, RunningMeasured};
use crate::stand_in::Fixture;
use shoal_protocol::rank::Band;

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
        margin: 0,
        swapped: 0,
        cached: 0,
        pause,
        backfilled: false,
        by_hand: false,
        interruptions: Default::default(),
    }
}

#[test]
fn a_command_gives_what_it_holds_and_has_yet_to_use() {
    let gives = |run: &RunningMeasured| command_gives(run).map(|gives| gives.beside_margin);
    assert_eq!(
        gives(&command(8 * GIB, 2 * GIB, PauseState::Running)),
        Some(8 * GIB)
    );
    // Past its estimate, it gives what it holds.
    assert_eq!(
        gives(&command(GIB, 3 * GIB, PauseState::Running)),
        Some(3 * GIB)
    );
    // Paused, it gives what stays in RAM, once its reclaim showed that.
    let since = std::time::Instant::now();
    let paused = command(8 * GIB, GIB, PauseState::Paused { since });
    assert_eq!(gives(&paused), Some(GIB));
    let reclaiming = command(8 * GIB, 6 * GIB, PauseState::Reclaiming { since });
    assert_eq!(command_gives(&reclaiming), None);
}

/// A running command that has run for `active` minutes of the `runs_for`
/// it is predicted to take.
fn timed(active: u64, runs_for: u64, backfilled: bool) -> RunningMeasured {
    let minutes = |count| Duration::from_secs(count * 60);
    RunningMeasured {
        active: minutes(active),
        runs_for: Some(minutes(runs_for)),
        backfilled,
        ..command(4 * GIB, GIB, PauseState::Running)
    }
}

fn finishing() -> Band {
    Band::Ranked {
        priority: shoal_protocol::priority::Priority::NORMAL,
        tier: shoal_protocol::rank::Tier::Finishing,
    }
}

#[test]
fn a_command_gives_way_with_the_time_it_has_left() {
    let giver = CommandGiver::of(&timed(6, 10, false))
        .map(|command| command.giver(&"command".into(), finishing()));

    let giver = giver.expect("a running command gives its memory back");
    assert_eq!(giver.ends_in, Some(Duration::from_secs(4 * 60)));
    assert_eq!(giver.band, finishing());
    assert!(!giver.settling);
}

#[test]
fn a_command_that_overran_the_booking_it_passed_gives_way_to_any_claim() {
    let band = |run: &RunningMeasured| {
        CommandGiver::of(run).map(|command| command.giver(&"command".into(), finishing()).band)
    };

    assert_eq!(band(&timed(12, 10, true)), Some(Band::Unranked));
    assert_eq!(
        band(&timed(8, 10, true)),
        Some(finishing()),
        "not yet past it"
    );
    assert_eq!(
        band(&timed(12, 10, false)),
        Some(finishing()),
        "it passed none"
    );
}

#[test]
fn a_command_too_young_to_have_shown_its_size_settles() {
    let young = RunningMeasured {
        active: SHOWS_SIZE / 2,
        ..command(4 * GIB, GIB, PauseState::Running)
    };
    let giver =
        CommandGiver::of(&young).map(|command| command.giver(&"command".into(), finishing()));

    assert!(giver.is_some_and(|giver| giver.settling));
}

#[test]
fn a_command_started_by_hand_gives_nothing_back() {
    let started = RunningMeasured {
        by_hand: true,
        ..command(4 * GIB, GIB, PauseState::Running)
    };

    assert_eq!(CommandGiver::of(&started), None);
}

/// A command's margin it has yet to use goes apart from the rest of what
/// it gives, since the running builds' pooled reserve holds it.
#[test]
fn a_command_gives_its_unused_margin_apart() {
    let run = RunningMeasured {
        margin: 4 * GIB,
        ..command(10 * GIB, 8 * GIB, PauseState::Running)
    };
    let gives = command_gives(&run).unwrap();
    // It has 2 GiB left to use, all of it its margin's.
    assert_eq!((gives.beside_margin, gives.margin), (8 * GIB, 2 * GIB));
}
