use super::*;
use crate::stand_in::Fixture;
use crate::state::AgentState;
use crate::state::ExecutionState;
use crate::state::TurnFailure;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent::Agent;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::seeds;
use std::sync::Arc;

/// The turn generation the space `id` records.
async fn turn(fixture: &Fixture, id: &SpaceId) -> i64 {
    store::turn(&fixture.agents.store.state(), id)
}

#[tokio::test]
async fn turn_generations_count_turn_starts_and_continue_after_the_state_goes() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    let id = workspace.id.clone();
    let execution = |name: &'static str| {
        let id = id.clone();
        (fixture.agents.store)
            .write(move |db| seeds::bare_execution(db, name, &id, ExecutionState::Running))
    };
    execution("agent").await.unwrap();
    let selected = SpaceSelector::id(&workspace.id);
    let report = |state, execution: &str| {
        fixture.agents.set_agent_state(
            &*fixture.daemon,
            &selected,
            state,
            Some(execution.into()),
            None,
        )
    };
    report(AgentState::Working, "agent").await.unwrap();
    let first = turn(&fixture, &workspace.id).await;
    for state in [AgentState::Working, AgentState::Idle, AgentState::Waiting] {
        report(state, "agent").await.unwrap();
        assert_eq!(turn(&fixture, &workspace.id).await, first, "{state:?}");
    }
    report(AgentState::Working, "agent").await.unwrap();
    assert_eq!(turn(&fixture, &workspace.id).await, first + 1);

    // The state goes with its execution, and the next one counts on.
    let ended = id.clone();
    (fixture.agents.store)
        .write(move |db| seeds::ended_space_executions(db, &ended))
        .await
        .unwrap();
    execution("next").await.unwrap();
    report(AgentState::Idle, "next").await.unwrap();
    assert_eq!(turn(&fixture, &workspace.id).await, first + 2);
}

#[tokio::test]
async fn an_interrupt_stays_with_the_execution_whose_turn_it_ended() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    let id = workspace.id.clone();
    fixture
        .agents
        .store
        .write(move |db| {
            for execution in ["first", "second"] {
                seeds::bare_execution(db, execution, &id, ExecutionState::Running)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let selected = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .end_interrupted_turn(&*fixture.daemon, &selected, Some("first".into())))
    .await
    .unwrap();
    // A report that says nothing of an interrupt, from another execution.
    (fixture.agents.set_agent_state(
        &*fixture.daemon,
        &selected,
        AgentState::Idle,
        Some("second".into()),
        None,
    ))
    .await
    .unwrap();
    let interrupted = interrupted(&fixture.agents.store.state(), &"second".into());
    assert!(!interrupted);
}

#[tokio::test]
async fn a_hook_reported_interrupt_leaves_the_working_agent_idle_and_unmarked() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    let id = workspace.id.clone();
    (fixture.agents.store)
        .write(move |db| seeds::bare_execution(db, "agent", &id, ExecutionState::Running))
        .await
        .unwrap();
    let selected = SpaceSelector::id(&workspace.id);
    let report = |state, turn_end| {
        fixture.agents.report_agent_state(
            &*fixture.daemon,
            &selected,
            state,
            Some("agent".into()),
            None,
            turn_end,
            None,
        )
    };
    report(AgentState::Working, None).await.unwrap();
    let interrupt = TurnEnd {
        interrupted: true,
        ..TurnEnd::default()
    };

    let status = report(AgentState::Idle, Some(interrupt)).await.unwrap();

    assert_eq!(status.state, AgentState::Idle);
    assert!(!interrupted(&fixture.agents.store.state(), &"agent".into()));
}

#[tokio::test]
async fn a_failed_turn_leaves_the_agent_idle() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    fixture
        .agents
        .set_agent_state(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    let status = fixture
        .agents
        .report_turn_failure(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            TurnFailure::Overloaded.into(),
            None,
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(status.state, AgentState::Idle);
    let read = fixture.recorded.turns_read.lock().unwrap().clone();
    assert_eq!(
        read,
        std::slice::from_ref(&workspace.id),
        "usage reads the failed turn"
    );
}

#[tokio::test]
async fn an_ended_turn_starts_the_prompt_cache_lifetime_until_the_agent_works_again() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("agent").await;
    let hour = TurnEnd {
        prompt_cache_secs: Some(3600),
        ..TurnEnd::default()
    };
    let ended = fixture
        .agents
        .end_agent_turn(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            None,
            None,
            hour,
        )
        .await
        .unwrap();
    assert_eq!(ended.state, AgentState::Idle);
    assert_eq!(
        ended.prompt_cache_expires_at,
        Some(ended.since + std::time::Duration::from_secs(3600))
    );
    // Another idle report, such as an idle prompt's, keeps the expiry.
    let repeated = fixture
        .agents
        .set_agent_state(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            AgentState::Idle,
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(repeated, ended);
    // Working drops it, and idle without an ended turn knows none.
    for state in [AgentState::Working, AgentState::Idle] {
        let status = fixture
            .agents
            .set_agent_state(
                &*fixture.daemon,
                &SpaceSelector::id(&workspace.id),
                state,
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(status.prompt_cache_expires_at, None, "{state:?}");
    }
    // A turn whose agent knows no lifetime gets the default one. Working
    // first makes the turn's end start a new `since`.
    fixture
        .agents
        .set_agent_state(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    let unknown = fixture
        .agents
        .end_agent_turn(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            None,
            None,
            TurnEnd::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        unknown.prompt_cache_expires_at,
        Some(unknown.since + std::time::Duration::from_secs(1800))
    );
}

#[tokio::test]
async fn the_agents_ai_tool_decides_its_prompt_cache_lifetime() {
    let fixture =
        Fixture::with_config("[agents.profiles.claude]\nprompt_cache_minutes = 5\n").await;
    let workspace = fixture.workspace("agent").await;
    let claude = Agent::from("claude");
    let execution = fixture.execution(&workspace, "agent", Some(claude)).await;
    let reported = TurnEnd {
        prompt_cache_secs: Some(3600),
        ..TurnEnd::default()
    };
    let space = SpaceSelector::id(&workspace.id);
    let ended = (fixture.agents)
        .end_agent_turn(&*fixture.daemon, &space, Some(execution), None, reported)
        .await
        .unwrap();
    assert_eq!(
        ended.prompt_cache_expires_at,
        Some(ended.since + std::time::Duration::from_secs(300))
    );
}

#[tokio::test]
async fn a_chat_stopped_or_removed_before_the_write_takes_no_report() {
    let fixture = Fixture::new().await;
    let chat = fixture.chat("talk").await;
    // The report was checked against the running chat; the stop, then the
    // removal, commit before it is written.
    type End = fn(&shoal_store::Write<'_>, &SpaceId) -> anyhow::Result<()>;
    let ends: [(&str, End); 2] = [
        ("stopped", |tx, id| seeds::ended_space_executions(tx, id)),
        ("removed", |tx, id| seeds::forget_space(tx, id)),
    ];
    for (ended, end) in ends {
        let id = chat.clone();
        let records = fixture.agents.records.clone();
        let saved = fixture
            .agents
            .store
            .write(move |tx| {
                end(tx, &id)?;
                let report = Report {
                    space: id.clone(),
                    state: AgentState::Working,
                    execution: None,
                    at: UnixTime::from_seconds(1),
                    prompt_cache_expires_at: None,
                    failed: false,
                    interrupted: None,
                    woken: false,
                };
                Ok((save(tx, &*records, &report)?, get(&tx.state(), &id)))
            })
            .await
            .unwrap();
        assert_eq!(saved, ((None, FollowUps::default()), None), "{ended}");
    }
}

async fn workspace(fixture: &Arc<Fixture>) -> crate::model::Workspace {
    fixture.workspace("agent").await
}

#[tokio::test]
async fn a_forgotten_execution_keeps_its_turn_in_the_record_it_saved() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
    let id = workspace.id.clone();
    fixture
        .agents
        .store
        .write(move |db| {
            for execution in ["stopped", "exited"] {
                seeds::bare_execution(db, execution, &id, ExecutionState::Unknown)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    (fixture
        .agents
        .seed_stopping(&*fixture.daemon, &workspace.id, &"stopped".into(), &agent))
    .await
    .unwrap();
    for execution in [ExecutionId::from("stopped"), ExecutionId::from("exited")] {
        fixture
            .agents
            .set_agent_state(
                &*fixture.daemon,
                &SpaceSelector::id(&workspace.id),
                AgentState::Idle,
                Some(execution.clone()),
                None,
            )
            .await
            .unwrap();
        fixture
            .agents
            .forget_execution(&*fixture.daemon, &execution)
            .await
            .unwrap();
    }

    let record = fixture
        .agents
        .saved_record(&"stopped".into())
        .await
        .unwrap();
    assert_eq!(record.turn, Some(AgentState::Idle));
    // An execution that saved no record stopped nothing to keep a turn for.
    assert!(
        fixture
            .agents
            .saved_of(&"exited".into())
            .await
            .unwrap()
            .is_none(),
        "a turn alone must not make a recovery record"
    );
}

fn report(state: AgentState, execution: &str, at: i64) -> Report {
    Report {
        space: "work".into(),
        state,
        execution: Some(execution.into()),
        at: UnixTime::from_seconds(at),
        prompt_cache_expires_at: None,
        failed: false,
        interrupted: None,
        woken: false,
    }
}

fn idle_recorded(execution: &str, cache: Option<i64>, interrupted: bool) -> Recorded {
    Recorded {
        state: AgentState::Idle,
        execution: Some(execution.into()),
        since: UnixTime::from_seconds(10),
        prompt_cache_expires_at: cache.map(UnixTime::from_seconds),
        interrupted,
        failed_wake: Some(super::store::FailedWake {
            error: "busy".into(),
            told: false,
        }),
    }
}

/// A repeated state keeps its start, and the same idle execution its
/// prompt cache and interrupt.
#[test]
fn a_repeated_idle_report_keeps_its_start_cache_and_interrupt() {
    let recorded = idle_recorded("agent", Some(300), true);
    let next = report(AgentState::Idle, "agent", 20).recorded_over(Some(&recorded));
    assert_eq!(next, recorded);
}

/// An idle report's own cache expiry and interrupt replace the recorded
/// ones.
#[test]
fn an_idle_report_s_cache_and_interrupt_replace_the_recorded_ones() {
    let recorded = idle_recorded("agent", Some(300), true);
    let ended = Report {
        prompt_cache_expires_at: Some(UnixTime::from_seconds(600)),
        interrupted: Some(false),
        ..report(AgentState::Idle, "agent", 20)
    };
    let next = ended.recorded_over(Some(&recorded));
    assert_eq!(
        (next.prompt_cache_expires_at, next.interrupted),
        (Some(UnixTime::from_seconds(600)), false)
    );
}

/// Another execution's report keeps neither the cache nor the interrupt of
/// the one before, though an idle state keeps its start.
#[test]
fn another_execution_s_report_drops_the_cache_and_interrupt() {
    let recorded = idle_recorded("earlier", Some(300), true);
    let next = report(AgentState::Idle, "agent", 20).recorded_over(Some(&recorded));
    assert_eq!(
        next,
        Recorded {
            execution: Some("agent".into()),
            prompt_cache_expires_at: None,
            interrupted: false,
            failed_wake: None,
            ..recorded
        }
    );
}

/// A working agent has no prompt cache, and a changed state starts when
/// it was reported.
#[test]
fn a_working_report_starts_anew_without_a_cache() {
    let recorded = idle_recorded("agent", Some(300), false);
    let next = report(AgentState::Working, "agent", 20).recorded_over(Some(&recorded));
    assert_eq!(
        (next.since, next.prompt_cache_expires_at, next.failed_wake),
        (UnixTime::from_seconds(20), None, None)
    );
}

#[tokio::test]
async fn a_report_that_changes_the_state_wakes_the_waits_for_agents() {
    let fixture = Fixture::new().await;
    let id = fixture.workspace("work").await.id;
    let records = fixture.agents.records.clone();
    let follow_ups = (fixture.agents.store)
        .write(move |tx| {
            let working = Report {
                space: id.clone(),
                execution: None,
                ..report(AgentState::Working, "agent", 10)
            };
            let (_, changed) = save(tx, &*records, &working)?;
            let (_, repeated) = save(tx, &*records, &working)?;
            Ok((changed, repeated))
        })
        .await
        .unwrap();
    assert_eq!(
        follow_ups,
        (FollowUps::wake(Wake::Agents), FollowUps::default())
    );
}
