use shoal_core::test_support::stalls::guard;
use shoal_selectors::Selector;
use std::{sync::Arc, time::Duration};

use crate::agent_operations::AgentOperations;
use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::callers::Caller;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;

use super::{
    deferred::Standing,
    record::{self, Recorded},
};
use crate::{
    config::permissions::PermissionChange,
    executions::ExecutionKind,
    follow_ups::FollowUps,
    model::{AgentRestart, RestartOutcome, RestartWait, Workspace},
    stand_in::Fixture,
    state::AgentState,
};

async fn track(
    fixture: &Fixture,
    workspace: &Workspace,
    id: &ExecutionId,
    name: &str,
    recover: bool,
) {
    fixture
        .agents
        .track_agent(
            &*fixture.daemon,
            id,
            &shoal_protocol::executions::TrackedAgent::named(name),
            &workspace.id,
            &workspace.name,
            recover,
            Duration::ZERO,
        )
        .await;
}

async fn skipped(fixture: &Fixture, workspace: &Workspace) -> String {
    skipped_with(fixture, workspace, now()).await
}

async fn skipped_with(fixture: &Fixture, workspace: &Workspace, restart: AgentRestart) -> String {
    let space = SpaceSelector::id(&workspace.id);
    let outcome =
        fixture
            .agents
            .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart);
    match outcome.await.unwrap() {
        RestartOutcome::Skipped { reason, .. } | RestartOutcome::Absent { reason, .. } => reason,
        other => panic!("expected the restart skipped: {other:?}"),
    }
}

#[tokio::test]
async fn a_space_whose_agent_cannot_restart_is_skipped_with_why() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("agents").await;
    let reason = skipped(&fixture, &workspace).await;
    assert!(reason.contains("no agent"), "{reason}");

    let custom = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    track(&fixture, &workspace, &custom.plan.id, "custom", false).await;
    let reason = skipped(&fixture, &workspace).await;
    assert!(reason.contains("resume"), "{reason}");
    assert!(!*custom.stop.borrow());

    track(&fixture, &workspace, &custom.plan.id, "claude", true).await;
    fixture
        .agents
        .stop_for_overload(
            &*fixture.daemon,
            crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE),
        )
        .await;
    let reason = skipped(&fixture, &workspace).await;
    assert!(reason.contains("critical memory pressure"), "{reason}");
    assert!(
        reason.contains(&format!(
            "shoal queue start {}",
            Selector::from(workspace.number)
        )),
        "{reason}"
    );
}

#[tokio::test]
async fn a_space_named_restart_answers_once_its_agent_runs_again() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("agents").await;
    let execution = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    track(&fixture, &workspace, &id, "claude", true).await;
    let restart = AgentRestart {
        in_place: true,
        ..now()
    };
    let restarting = tokio::spawn({
        let (fixture, space) = (fixture.clone(), SpaceSelector::id(&workspace.id));
        async move {
            fixture
                .agents
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart)
                .await
        }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, &id, None)
            .await
            .unwrap()
    );
    fixture.agents.agent_started(&*fixture.daemon, &id).await;
    let RestartOutcome::Restarted { agent, .. } = restarting.await.unwrap().unwrap() else {
        panic!("expected the agent restarted");
    };
    assert_eq!(agent.name(), "claude");
    assert!(recorded(&fixture).await.is_empty());
}

#[tokio::test]
async fn a_restart_waiting_for_processes_answers_what_it_waits_for() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("agents").await;
    let execution = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    track(&fixture, &workspace, &id, "claude", true).await;
    let restarting = tokio::spawn({
        let (fixture, space) = (fixture.clone(), SpaceSelector::id(&workspace.id));
        async move {
            fixture
                .agents
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, now())
                .await
        }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    fixture
        .agents
        .notify_restore_waits(&*fixture.daemon, &id, "PID 7 survives")
        .await;
    let waits = RestartWait::Processes {
        issue: "PID 7 survives".into(),
    };
    assert_eq!(
        restarting.await.unwrap().unwrap(),
        RestartOutcome::Waits {
            agent: "claude".into(),
            waits,
        }
    );
}

async fn working(fixture: &Fixture) -> (Workspace, crate::executions::StartedExecution) {
    let workspace = fixture.workspace("agents").await;
    let execution = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    track(fixture, &workspace, &execution.plan.id, "claude", true).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, AgentState::Working, None, None))
    .await
    .unwrap();
    (workspace, execution)
}

async fn recorded(fixture: &Fixture) -> Vec<Recorded> {
    fixture
        .agents
        .store
        .read(|db| record::all(db.state()))
        .await
        .unwrap()
}

fn now() -> AgentRestart {
    AgentRestart {
        now: true,
        ..AgentRestart::default()
    }
}

impl crate::Agents {
    async fn restart_outcome(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        caller: &Caller,
        space: &SpaceSelector,
        wanted: Option<&crate::agent::Agent>,
        restart: AgentRestart,
    ) -> anyhow::Result<RestartOutcome> {
        let answer = self.restart_space(daemon, caller, space, wanted, restart);
        Ok(answer.await?.outcome)
    }
}

fn waiting() -> AgentRestart {
    AgentRestart {
        in_place: true,
        ..AgentRestart::default()
    }
}

#[tokio::test]
async fn a_restart_waiting_for_the_turn_is_recorded_until_the_turn_ends() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let outcome = fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting())
        .await;
    let waits = RestartOutcome::Waits {
        agent: "claude".into(),
        waits: RestartWait::Turn,
    };
    assert_eq!(outcome.unwrap(), waits);
    let restart = Recorded {
        space_id: workspace.id.clone(),
        execution: execution.plan.id.clone(),
        restart: waiting(),
        asked_by: None,
        begun: false,
    };
    assert_eq!(recorded(&fixture).await, [restart]);
    let id = workspace.id.clone();
    let listed = (fixture.agents.store)
        .write(move |db| record::current(&db.state(), &id))
        .await
        .unwrap();
    assert_eq!(listed, Some(waiting()));
    fixture
        .agents
        .restart_finished_turns(
            &(fixture.daemon.clone() as Arc<dyn crate::daemon::Daemon>),
            &Default::default(),
        )
        .await
        .unwrap();
    assert!(!*execution.stop.borrow());

    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, AgentState::Idle, None, None))
    .await
    .unwrap();
    fixture
        .agents
        .restart_finished_turns(
            &(fixture.daemon.clone() as Arc<dyn crate::daemon::Daemon>),
            &Default::default(),
        )
        .await
        .unwrap();
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    assert!(
        fixture
            .agents
            .settle_restart(&*fixture.daemon, &execution.plan.id)
            .await
            .unwrap()
            .0
    );
    assert_eq!(recorded(&fixture).await.len(), 1);
    fixture
        .agents
        .restart_finished_turns(
            &(fixture.daemon.clone() as Arc<dyn crate::daemon::Daemon>),
            &Default::default(),
        )
        .await
        .unwrap();
    run_again(&fixture, &execution.plan.id).await;
    while !recorded(&fixture).await.is_empty() {
        tokio::task::yield_now().await;
    }
    assert!(!fixture.agents.restarting(&execution.plan.id).await);
}

#[tokio::test]
async fn a_restart_of_another_agent_leaves_the_running_one_and_its_kept_restart() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let restart = |wanted: &'static str, restart: AgentRestart| {
        let (fixture, space) = (fixture.clone(), space.clone());
        async move {
            let wanted = crate::agent::Agent::from(wanted);
            (fixture.agents)
                .restart_outcome(
                    &*fixture.daemon,
                    Caller::root(),
                    &space,
                    Some(&wanted),
                    restart,
                )
                .await
                .unwrap()
        }
    };
    let kept = restart("claude", waiting()).await;
    assert!(matches!(kept, RestartOutcome::Waits { .. }), "{kept:?}");

    let codex = restart("codex", now()).await;
    assert_eq!(
        codex,
        RestartOutcome::Absent {
            agent: Some("codex".into()),
            reason: "no codex agent runs there".into(),
        }
    );
    assert_eq!(recorded(&fixture).await.len(), 1);
    assert!(!*execution.stop.borrow());
}

#[tokio::test]
async fn a_restart_the_line_took_waits_for_the_turn_a_newer_request_waits_for() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let sequential = AgentRestart {
        sequential: true,
        ..now()
    };
    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, AgentState::Idle, None, None))
    .await
    .unwrap();
    let in_line = (fixture.agents.restart_outcome(
        &*fixture.daemon,
        Caller::root(),
        &space,
        None,
        sequential,
    ))
    .await
    .unwrap();
    assert!(
        matches!(
            in_line,
            RestartOutcome::Waits {
                waits: RestartWait::Line,
                ..
            }
        ),
        "{in_line:?}"
    );
    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, AgentState::Working, None, None))
    .await
    .unwrap();
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    assert!(
        !fixture
            .agents
            .act_on_restart(&*fixture.daemon, &workspace.id)
            .await
    );
    assert!(!*execution.stop.borrow());
    assert!(!recorded(&fixture).await[0].restart.now);
}

#[tokio::test]
async fn a_recorded_restart_goes_when_its_agent_exits_first() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    let id = execution.plan.id.clone();
    (fixture
        .agents
        .finish_execution(&*fixture.daemon, id, ExecutionKind::Command, Some(0)))
    .await
    .unwrap();
    assert!(
        !fixture
            .agents
            .act_on_restart(&*fixture.daemon, &workspace.id)
            .await
    );
    assert!(recorded(&fixture).await.is_empty());
}

#[tokio::test]
async fn a_recorded_restart_waits_for_the_agent_of_a_reattaching_wrapper() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    // A daemon that took over connects the wrapper before it tracks the
    // agent again.
    let id = &execution.plan.id;
    fixture.agents.detach_execution(&*fixture.daemon, id).await;
    let token = execution.plan.scope_token.clone();
    let kind = ExecutionKind::Command;
    let mut connections = fixture.agents.executions().connections().await;
    let _stop = (connections.connect(id, kind, &workspace.id, token, None, false)).await;
    drop(connections);
    let [restart] = recorded(&fixture).await.try_into().unwrap();
    let agents = fixture.agents.running_agents().await.unwrap();
    let standing = fixture.agents.standing(&restart, &agents).await.unwrap();
    assert!(matches!(standing, Standing::Waits));
}

async fn fail_after_the_turn(
    fixture: &Arc<Fixture>,
    workspace: &Workspace,
    execution: &crate::executions::StartedExecution,
    caller: &Caller,
) {
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, caller, &space, None, waiting()))
    .await
    .unwrap();
    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, AgentState::Idle, None, None))
    .await
    .unwrap();
    let acting = tokio::spawn({
        let (fixture, id) = (fixture.clone(), workspace.id.clone());
        async move { fixture.agents.act_on_restart(&*fixture.daemon, &id).await }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    let id = &execution.plan.id;
    fixture
        .agents
        .fail_restart(&*fixture.daemon, id, FAILURE.into())
        .await;
    assert!(!acting.await.unwrap());
}

const FAILURE: &str = "automatic restore failed";

#[tokio::test]
async fn a_deferred_restart_that_fails_reaches_the_user() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    fail_after_the_turn(&fixture, &workspace, &execution, Caller::root()).await;
    let alerts = fixture.user_alerts();
    assert!(
        matches!(&alerts[..], [(AlertKind::RecoveryBlocked, Some(space), message)]
            if *space == workspace.id && message.contains(FAILURE)),
        "{alerts:?}"
    );
}

#[tokio::test]
async fn a_sequential_restart_answers_once_in_the_line_which_restarts_its_agent() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = fixture.workspace("agents").await;
    let execution = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    track(&fixture, &workspace, &id, "claude", true).await;
    let line = tokio::spawn(crate::restarts::run_line(
        fixture.agents.clone(),
        fixture.daemon.clone(),
    ));
    let restart = AgentRestart {
        sequential: true,
        in_place: true,
        ..now()
    };
    let space = SpaceSelector::id(&workspace.id);
    let outcome = fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart)
        .await
        .unwrap();
    assert!(
        matches!(
            outcome,
            RestartOutcome::Waits {
                waits: RestartWait::Line,
                ..
            }
        ),
        "{outcome:?}"
    );
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, &id, None)
            .await
            .unwrap()
    );
    fixture.agents.agent_started(&*fixture.daemon, &id).await;
    while !recorded(&fixture).await.is_empty() {
        tokio::task::yield_now().await;
    }
    line.abort();
}

async fn run_again(fixture: &Fixture, id: &ExecutionId) {
    fixture
        .agents
        .settle_restart(&*fixture.daemon, id)
        .await
        .unwrap();
    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, id, None)
            .await
            .unwrap()
    );
    fixture.agents.agent_started(&*fixture.daemon, id).await;
}

#[tokio::test]
async fn a_newer_request_restarts_now_with_the_permission_change_of_the_one_it_supersedes() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let push = PermissionChange::assigned("push=direct").unwrap();
    let waiting = AgentRestart {
        change: Some(push.clone()),
        ..waiting()
    };
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting))
    .await
    .unwrap();
    let restarting = tokio::spawn({
        let (fixture, space) = (fixture.clone(), space.clone());
        async move {
            fixture
                .agents
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, now())
                .await
        }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    assert_eq!(fixture.agents.restart_change(&id).await, Some(push.clone()));
    let [begun] = &recorded(&fixture).await[..] else {
        panic!("expected the restart recorded");
    };
    assert!(begun.begun);
    assert_eq!(begun.restart.change, Some(push));
    run_again(&fixture, &id).await;
    let outcome = restarting.await.unwrap().unwrap();
    assert!(
        matches!(outcome, RestartOutcome::Restarted { .. }),
        "{outcome:?}"
    );
    assert!(recorded(&fixture).await.is_empty());
}

#[tokio::test]
async fn a_request_after_the_restart_settled_restarts_the_agent_again_once_it_runs() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let in_place = AgentRestart {
        in_place: true,
        ..now()
    };
    let request = |restart: AgentRestart| {
        let (fixture, space) = (fixture.clone(), space.clone());
        tokio::spawn(async move {
            fixture
                .agents
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart)
                .await
        })
    };
    let first = request(in_place.clone());
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    assert!(
        fixture
            .agents
            .settle_restart(&*fixture.daemon, &id)
            .await
            .unwrap()
            .0
    );
    let second = request(in_place.clone());
    while !recorded(&fixture).await.iter().any(|kept| !kept.begun) {
        tokio::task::yield_now().await;
    }
    run_again(&fixture, &id).await;
    first.await.unwrap().unwrap();
    assert!(!fixture.agents.restarting(&id).await);

    fixture
        .agents
        .restart_finished_turns(
            &(fixture.daemon.clone() as Arc<dyn crate::daemon::Daemon>),
            &Default::default(),
        )
        .await
        .unwrap();
    while !fixture.agents.restarting(&id).await {
        tokio::task::yield_now().await;
    }
    run_again(&fixture, &id).await;
    let outcome = second.await.unwrap().unwrap();
    assert!(
        matches!(outcome, RestartOutcome::Restarted { .. }),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn a_cancel_drops_the_recorded_restart_and_its_permission_change() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let restart = AgentRestart {
        change: Some(PermissionChange::assigned("push=direct").unwrap()),
        ..waiting()
    };
    (fixture.agents.restart_outcome(
        &*fixture.daemon,
        Caller::root(),
        &space,
        None,
        restart.clone(),
    ))
    .await
    .unwrap();
    assert_eq!(
        fixture
            .agents
            .cancel_restart(&*fixture.daemon, &space)
            .await
            .unwrap(),
        Some(restart)
    );
    assert!(recorded(&fixture).await.is_empty());
    assert_eq!(
        fixture
            .agents
            .cancel_restart(&*fixture.daemon, &space)
            .await
            .unwrap(),
        None
    );

    let restarting = tokio::spawn({
        let (fixture, space) = (fixture.clone(), space.clone());
        async move {
            fixture
                .agents
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, now())
                .await
        }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    assert_eq!(fixture.agents.restart_change(&id).await, None);
    run_again(&fixture, &id).await;
    restarting.await.unwrap().unwrap();
}

#[tokio::test]
async fn the_end_of_a_recorded_restart_keeps_an_identical_newer_one() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, AgentState::Idle, None, None))
    .await
    .unwrap();
    fixture
        .agents
        .restart_finished_turns(
            &(fixture.daemon.clone() as Arc<dyn crate::daemon::Daemon>),
            &Default::default(),
        )
        .await
        .unwrap();
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    assert!(
        fixture
            .agents
            .settle_restart(&*fixture.daemon, &id)
            .await
            .unwrap()
            .0
    );
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    run_again(&fixture, &id).await;
    let action = shoal_daemon_base::claims::ClaimKind::RestartAction;
    (fixture
        .agents
        .claims
        .released(action, workspace.id.as_str()))
    .await
    .unwrap();
    assert_eq!(recorded(&fixture).await.len(), 1);
}

#[tokio::test]
async fn a_request_whose_restart_went_with_its_space_is_answered() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let in_place = AgentRestart {
        in_place: true,
        ..now()
    };
    let request = || {
        let (fixture, space, restart) = (fixture.clone(), space.clone(), in_place.clone());
        tokio::spawn(async move {
            fixture
                .agents
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart)
                .await
        })
    };
    let _first = request();
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    assert!(
        fixture
            .agents
            .settle_restart(&*fixture.daemon, &execution.plan.id)
            .await
            .unwrap()
            .0
    );
    // It waits for the agent the first starts. Its record is in the store
    // before it waits for it, so the test waits for the request itself: a
    // pass that ran in between would miss it.
    let second = request();
    while fixture.agents.restarts.waiters.waiting().is_empty() {
        tokio::task::yield_now().await;
    }
    (fixture.agents.store)
        .write(|tx| {
            let state = tx.state();
            for operation in shoal_store::operation_kinds::all::<AgentOperations>(&state) {
                AgentOperations::finish(tx, operation.id);
            }
            Ok(())
        })
        .await
        .unwrap();
    fixture
        .agents
        .restart_finished_turns(
            &(fixture.daemon.clone() as Arc<dyn crate::daemon::Daemon>),
            &Default::default(),
        )
        .await
        .unwrap();
    let outcome = second.await.unwrap().unwrap();
    assert!(
        matches!(outcome, RestartOutcome::Skipped { .. }),
        "{outcome:?}"
    );
}

fn recorded_for(execution: &str) -> Recorded {
    Recorded {
        space_id: "space".into(),
        execution: execution.into(),
        restart: AgentRestart {
            now: true,
            ..waiting()
        },
        asked_by: None,
        begun: false,
    }
}

fn begin_recorded(
    tx: &shoal_store::Write<'_>,
    recorded: &Recorded,
    claim: Option<shoal_daemon_base::claims::ClaimId>,
) -> anyhow::Result<record::Attempt> {
    let answers = super::answers::Answers::default();
    match record::request(
        tx,
        recorded,
        None,
        claim,
        (
            &answers,
            super::answers::Waiter::Request,
            Default::default(),
        ),
    )? {
        (record::Taken::Begun(attempt, _), _) => Ok(attempt),
        (taken, _) => anyhow::bail!("expected the restart begun, not {taken:?}"),
    }
}

#[tokio::test]
async fn a_restart_follows_its_agent_to_the_new_wrapper_with_the_restart_kept_for_it() {
    use super::decide::Event;
    use crate::state::ExecutionState;
    let fixture = Arc::new(Fixture::new().await);
    let (old, entry) = (
        recorded_for("old"),
        shoal_ids::queue_entry_ids::QueueEntryId::generate(),
    );
    let kept = Recorded {
        restart: now(),
        ..old.clone()
    };
    let (restarted_from, follow_ups) = fixture
        .agents
        .store
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &old.space_id)?;
            let space = &old.space_id;
            shoal_store::test_support::seeds::bare_execution(
                tx,
                "new",
                space,
                ExecutionState::Running,
            )?;
            begin_recorded(tx, &old, None)?;
            let _ = record::settle(tx, &old.execution)?;
            let _ = record::step(tx, &old.execution, &Event::HandOver(&"claude".into(), &[]))?;
            let _ = record::step(tx, &old.execution, &Event::Starts(&entry))?;
            let _ = record::keep(tx, &kept)?;
            let registered = record::registered(tx, &entry, &"new".into())?;
            let registration = crate::executions::registrations::get(&tx.state(), &"new".into());
            Ok((registration.restarted_from, registered))
        })
        .await
        .unwrap();
    assert_eq!(follow_ups, FollowUps::default());
    assert_eq!(restarted_from, [ExecutionId::from("old")]);
    let under_way = Recorded {
        begun: true,
        ..recorded_for("new")
    };
    let kept = Recorded {
        restart: now(),
        ..recorded_for("new")
    };
    assert_eq!(recorded(&fixture).await, [under_way, kept]);
    let started = (fixture.agents.store)
        .write(|tx| record::step(tx, &"new".into(), &Event::Started(None)))
        .await
        .unwrap();
    assert_ne!(started, FollowUps::default());
    assert_eq!(recorded(&fixture).await.len(), 1);
}

#[tokio::test]
async fn a_begun_restart_records_the_claim_that_carries_it_out() {
    let fixture = Arc::new(Fixture::new().await);
    let old = recorded_for("old");
    let deciding = shoal_daemon_base::claims::Wanted::exclusive(
        shoal_daemon_base::claims::ClaimKind::RestartDecision,
        [old.space_id.as_str()],
    );
    let deciding = fixture.agents.claims.take(deciding).await.unwrap();
    let claim = deciding.id();
    let claimed = fixture
        .agents
        .store
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &old.space_id)?;
            let generation = begin_recorded(tx, &old, Some(claim))?.generation;
            let state = tx.state();
            let operation =
                shoal_store::operation_kinds::get::<AgentOperations>(&state, generation);
            Ok(operation.is_some_and(|operation| operation.claimed()))
        })
        .await
        .unwrap();
    assert!(claimed);
}

#[tokio::test]
async fn a_begun_restart_takes_the_restart_kept_for_its_agent() {
    let fixture = Arc::new(Fixture::new().await);
    let begun = recorded_for("old");
    let change = PermissionChange::assigned("push=direct").unwrap();
    let kept = Recorded {
        restart: AgentRestart {
            change: Some(change.clone()),
            ..now()
        },
        ..begun.clone()
    };
    let taken = fixture
        .agents
        .store
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &begun.space_id)?;
            begin_recorded(tx, &begun, None)?;
            let (generation, _) = record::put(tx, &kept)?;
            let answers = super::answers::Answers::default();
            let (taken, _) = record::request(
                tx,
                &kept,
                Some(generation),
                None,
                (
                    &answers,
                    super::answers::Waiter::Request,
                    Default::default(),
                ),
            )?;
            Ok(matches!(taken, record::Taken::Joined(_)))
        })
        .await
        .unwrap();
    assert!(taken);
    let joined = Recorded {
        begun: true,
        restart: AgentRestart {
            change: Some(change),
            ..now()
        },
        ..recorded_for("old")
    };
    assert_eq!(recorded(&fixture).await, [joined]);
}

#[tokio::test]
async fn a_newer_request_for_another_agent_takes_no_permission_change_of_the_one_before() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, first) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let restart = AgentRestart {
        change: Some(PermissionChange::assigned("push=direct").unwrap()),
        ..waiting()
    };
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart))
    .await
    .unwrap();
    let ended = first.plan.id.clone();
    (fixture
        .agents
        .finish_execution(&*fixture.daemon, ended, ExecutionKind::Command, Some(0)))
    .await
    .unwrap();
    let next = fixture
        .agents
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    track(&fixture, &workspace, &next.plan.id, "claude", true).await;
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    let [recorded] = recorded(&fixture).await.try_into().unwrap();
    assert_eq!(recorded.execution, next.plan.id);
    assert_eq!(recorded.restart.change, None);
}

#[tokio::test]
async fn a_deferred_restart_that_fails_reaches_the_coordinator_that_asked() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let coordinator = fixture.workspace("coordinator").await;
    let caller = Caller {
        space_id: coordinator.id.clone(),
        execution: None,
        granted: None,
        access: shoal_daemon_base::callers::Access::Full,
        vouched: None,
        device: None,
    };
    fail_after_the_turn(&fixture, &workspace, &execution, &caller).await;
    let state = fixture.agents.store.state();
    let told = shoal_daemon_base::alerts::of_recipient(&state, Some(&coordinator.id));
    assert!(
        matches!(&told[..], [alert] if alert.message().contains(FAILURE)),
        "{told:?}"
    );
    assert!(fixture.user_alerts().is_empty());
}

#[tokio::test]
async fn a_recorded_restart_goes_with_its_agent_rather_than_restart_the_next() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let (workspace, first) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .restart_outcome(daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    let ended = first.plan.id.clone();
    (fixture
        .agents
        .finish_execution(daemon, ended, ExecutionKind::Command, Some(0)))
    .await
    .unwrap();
    let next = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    track(&fixture, &workspace, &next.plan.id, "claude", true).await;
    (fixture
        .agents
        .set_agent_state(daemon, &space, AgentState::Idle, None, None))
    .await
    .unwrap();
    assert!(!fixture.agents.act_on_restart(daemon, &workspace.id).await);
    assert!(!*next.stop.borrow());
    assert!(recorded(&fixture).await.is_empty());
}

async fn wrapped_agent(
    fixture: &Fixture,
) -> (
    Workspace,
    crate::protocol::Reattach,
    tokio::sync::watch::Receiver<bool>,
) {
    use crate::control::ProtectionExt as _;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("agents").await;
    let wrapper = crate::process::identity::capture(std::process::id())
        .unwrap()
        .unwrap();
    let started = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            Some(wrapper.clone()),
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = started.plan.id.clone();
    (fixture
        .agents
        .record_execution_child(id.clone(), Some(wrapper.clone()), wrapper.pid))
    .await
    .unwrap();
    track(fixture, &workspace, &id, "claude", true).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .set_agent_state(daemon, &space, AgentState::Working, None, None))
    .await
    .unwrap();
    let request = crate::protocol::Reattach {
        narrowing: Default::default(),
        mode: None,
        model: Default::default(),
        execution: id,
        wrapper: wrapper.clone(),
        child: Some(wrapper.clone()),
        group_id: wrapper.pid,
        scope_token: started.plan.scope_token.clone(),
        agent: Some("claude".into()),
        recover: true,
        running_ms: 0,
        awaiting_restore: Some(crate::model::Protection::restart()),
        between_runs: false,
        reports_status: false,
        space_number: None,
    };
    (workspace, request, started.stop)
}

async fn wait_for_processes(
    fixture: &Fixture,
    id: &ExecutionId,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    (fixture
        .agents
        .notify_restore_waits(&*fixture.daemon, id, "PID 7 survives"))
    .await;
}

async fn waiting_for_processes(
    fixture: &Arc<Fixture>,
    restart: AgentRestart,
) -> (Workspace, crate::protocol::Reattach) {
    let daemon = &*fixture.daemon;
    let (workspace, request, stop) = wrapped_agent(fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let restart = AgentRestart {
        now: false,
        ..restart
    };
    (fixture
        .agents
        .restart_outcome(daemon, Caller::root(), &space, None, restart))
    .await
    .unwrap();
    (fixture
        .agents
        .set_agent_state(daemon, &space, AgentState::Idle, None, None))
    .await
    .unwrap();
    let acting = tokio::spawn({
        let (fixture, space) = (fixture.clone(), workspace.id.clone());
        async move {
            fixture
                .agents
                .act_on_restart(&*fixture.daemon, &space)
                .await
        }
    });
    wait_for_processes(fixture, &request.execution, stop).await;
    assert!(!acting.await.unwrap());
    (workspace, request)
}

async fn take_over(
    fixture: &Fixture,
    request: &crate::protocol::Reattach,
) -> tokio::sync::watch::Receiver<bool> {
    fixture
        .agents
        .detach_execution(&*fixture.daemon, &request.execution)
        .await;
    (fixture.agents.reattach_execution(&*fixture.daemon, request))
        .await
        .unwrap()
        .stop
}

#[tokio::test]
async fn a_restart_waiting_for_processes_keeps_its_options_through_takeovers() {
    let fixture = Arc::new(Fixture::new().await);
    let daemon = &*fixture.daemon;
    let change = PermissionChange::assigned("push=direct").unwrap();
    let restart = AgentRestart {
        in_place: true,
        change: Some(change.clone()),
        ..now()
    };
    let (workspace, request) = waiting_for_processes(&fixture, restart).await;
    let space = SpaceSelector::id(&workspace.id);
    let cancelled = fixture.agents.cancel_restart(daemon, &space).await;
    assert_eq!(cancelled.unwrap(), None);
    let id = &request.execution;
    let mut wrapper = None;
    for _ in 0..2 {
        wrapper = Some(take_over(&fixture, &request).await);
        assert_eq!(
            fixture.agents.restart_change(id).await,
            Some(change.clone())
        );
        assert!(recorded(&fixture).await[0].begun);
    }
    assert!(
        fixture
            .agents
            .settle_restart(&*fixture.daemon, id)
            .await
            .unwrap()
            .0
    );
    let resumed = fixture
        .agents
        .resume_agent_execution(daemon, id, None)
        .await;
    assert!(resumed.unwrap());
    assert!(!*wrapper.unwrap().borrow());
    fixture.agents.agent_started(&*fixture.daemon, id).await;
    assert!(recorded(&fixture).await.is_empty());
}

#[tokio::test]
async fn a_restart_under_way_takes_no_prompt_its_agent_would_not_be_told() {
    let fixture = Arc::new(Fixture::new().await);
    fixture.configure(
        "[agents.profiles.claude]\ncommand = ['sh']\nresume_command = ['sh', '{session}']\n",
    );
    let (workspace, _request) = waiting_for_processes(&fixture, now()).await;
    let space = SpaceSelector::id(&workspace.id);
    let before = recorded(&fixture).await;
    let prompted = AgentRestart {
        prompt: Some("Check disk usage".into()),
        ..now()
    };
    let refused = (fixture.agents)
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, prompted)
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains("{prompt}"), "{refused:#}");
    assert_eq!(recorded(&fixture).await, before);
}

#[tokio::test]
async fn a_restart_begun_at_once_keeps_its_options_through_a_takeover() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, request, stop) = wrapped_agent(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let change = PermissionChange::assigned("push=direct").unwrap();
    let restart = AgentRestart {
        in_place: true,
        change: Some(change.clone()),
        ..now()
    };
    let restarting = tokio::spawn({
        let (fixture, space) = (fixture.clone(), space.clone());
        async move {
            (fixture.agents)
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart)
                .await
        }
    });
    wait_for_processes(&fixture, &request.execution, stop).await;
    let outcome = restarting.await.unwrap().unwrap();
    assert!(
        matches!(outcome, RestartOutcome::Waits { .. }),
        "{outcome:?}"
    );

    take_over(&fixture, &request).await;
    let id = &request.execution;
    assert_eq!(fixture.agents.restart_change(id).await, Some(change));
    assert!(
        fixture
            .agents
            .settle_restart(&*fixture.daemon, id)
            .await
            .unwrap()
            .0
    );
}

#[tokio::test]
async fn a_restart_under_way_keeps_the_options_of_a_request_it_took_through_a_takeover() {
    let fixture = Arc::new(Fixture::new().await);
    let earlier = PermissionChange::assigned("push=direct").unwrap();
    let restart = AgentRestart {
        change: Some(earlier.clone()),
        ..now()
    };
    let (workspace, request) = waiting_for_processes(&fixture, restart).await;
    let newer = PermissionChange::assigned("merge=direct").unwrap();
    let restart = AgentRestart {
        in_place: true,
        change: Some(newer.clone()),
        ..now()
    };
    let space = SpaceSelector::id(&workspace.id);
    let outcome = (fixture.agents)
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart)
        .await
        .unwrap();
    assert!(
        matches!(outcome, RestartOutcome::Waits { .. }),
        "{outcome:?}"
    );

    take_over(&fixture, &request).await;
    let id = &request.execution;
    let merged = PermissionChange::then(Some(earlier), Some(newer));
    assert_eq!(fixture.agents.restart_change(id).await, merged);
    assert!(
        fixture
            .agents
            .settle_restart(&*fixture.daemon, id)
            .await
            .unwrap()
            .0
    );
}

#[tokio::test]
async fn a_wrapper_that_reattaches_without_the_restarts_stop_lets_it_begin_again() {
    let fixture = Arc::new(Fixture::new().await);
    let (_workspace, request) = waiting_for_processes(&fixture, now()).await;
    let running = crate::protocol::Reattach {
        awaiting_restore: None,
        ..request
    };
    take_over(&fixture, &running).await;
    assert!(!recorded(&fixture).await[0].begun);
}

#[tokio::test]
async fn a_cancel_waits_for_the_decision_that_claims_the_space() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, _execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    let deciding = (fixture.agents.claim_restart_decision(&workspace.id))
        .await
        .unwrap();

    let cancelling = fixture.agents.cancel_restart(&*fixture.daemon, &space);
    tokio::pin!(cancelling);
    tokio::select! {
        _ = &mut cancelling => panic!("cancelled while another decision claimed the space"),
        () = guard("a refused claim", fixture.agents.claims.refused.notified()) => {}
    }
    assert_eq!(recorded(&fixture).await.len(), 1);
    deciding.release().await.unwrap();

    assert!(cancelling.await.unwrap().is_some());
    assert!(recorded(&fixture).await.is_empty());
}

#[tokio::test]
async fn a_recorded_restart_the_daemon_carries_out_waits() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, _execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, AgentState::Idle, None, None))
    .await
    .unwrap();
    let action = shoal_daemon_base::claims::Wanted::exclusive(
        shoal_daemon_base::claims::ClaimKind::RestartAction,
        [&workspace.id],
    );
    let acting = fixture.agents.claims.try_take(action).await.unwrap();
    let standing = async || {
        let recorded = recorded(&fixture).await;
        let agents = fixture.agents.running_agents().await.unwrap();
        (fixture.agents.standing(&recorded[0], &agents))
            .await
            .unwrap()
    };

    assert!(matches!(standing().await, super::deferred::Standing::Waits));
    drop(acting);
    assert!(matches!(standing().await, super::deferred::Standing::Due));
}

#[tokio::test]
async fn a_deferred_restart_whose_stop_never_arrived_waits_to_begin_again() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    (fixture
        .agents
        .set_agent_state(&*fixture.daemon, &space, AgentState::Idle, None, None))
    .await
    .unwrap();
    let acting = tokio::spawn({
        let (fixture, id) = (fixture.clone(), workspace.id.clone());
        async move { fixture.agents.act_on_restart(&*fixture.daemon, &id).await }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();

    let begun = fixture.agents.restart_attempt(&execution.plan.id).await;
    (fixture.agents)
        .restart_undelivered(&*fixture.daemon, &workspace.id, &execution.plan.id, begun)
        .await;
    assert!(!acting.await.unwrap());
    assert!(!recorded(&fixture).await[0].begun);
    let agents = fixture.agents.running_agents().await.unwrap();
    let standing = (fixture
        .agents
        .standing(&recorded(&fixture).await[0], &agents))
    .await;
    assert!(matches!(standing.unwrap(), Standing::Due));
}

#[tokio::test]
async fn a_request_whose_stop_never_arrived_is_answered_by_the_kept_restart() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, reattach, stop) = wrapped_agent(&fixture).await;
    let request = tokio::spawn({
        let (fixture, space) = (fixture.clone(), SpaceSelector::id(&workspace.id));
        async move {
            let in_place = AgentRestart {
                in_place: true,
                ..now()
            };
            (fixture.agents)
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, in_place)
                .await
        }
    });
    let mut stopped = stop;
    guard("the stop request", stopped.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    let running = crate::protocol::Reattach {
        awaiting_restore: None,
        ..reattach
    };
    let mut stop = take_over(&fixture, &running).await;
    assert!(!recorded(&fixture).await[0].begun);
    assert!(!request.is_finished());

    let acting = tokio::spawn({
        let (fixture, id) = (fixture.clone(), workspace.id.clone());
        async move { fixture.agents.act_on_restart(&*fixture.daemon, &id).await }
    });
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    run_again(&fixture, &running.execution).await;
    assert!(acting.await.unwrap());
    let outcome = request.await.unwrap().unwrap();
    assert!(
        matches!(outcome, RestartOutcome::Restarted { .. }),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn a_newer_request_answers_those_that_waited_for_an_undelivered_restart() {
    let fixture = Arc::new(Fixture::new().await);
    let daemon = &*fixture.daemon;
    let (workspace, reattach, mut stop) = wrapped_agent(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture
        .agents
        .restart_outcome(daemon, Caller::root(), &space, None, waiting()))
    .await
    .unwrap();
    let id = workspace.id.clone();
    let found = (fixture.agents.store)
        .read(move |db| record::find_generation(db.state(), &id))
        .await
        .unwrap();
    let (_, generation) = found.unwrap();
    let earlier =
        (fixture.agents.restarts.waiters).wait(&workspace.id, generation, None, Vec::new());
    (fixture
        .agents
        .set_agent_state(daemon, &space, AgentState::Idle, None, None))
    .await
    .unwrap();
    let acting = tokio::spawn({
        let (fixture, id) = (fixture.clone(), workspace.id.clone());
        async move { fixture.agents.act_on_restart(&*fixture.daemon, &id).await }
    });
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    let running = crate::protocol::Reattach {
        awaiting_restore: None,
        ..reattach
    };
    let mut stop = take_over(&fixture, &running).await;
    assert!(!acting.await.unwrap());

    let newer = tokio::spawn({
        let (fixture, space) = (fixture.clone(), space.clone());
        let in_place = AgentRestart {
            in_place: true,
            ..now()
        };
        async move {
            (fixture.agents)
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, in_place)
                .await
        }
    });
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    run_again(&fixture, &running.execution).await;
    let outcome = newer.await.unwrap().unwrap();
    assert!(
        matches!(outcome, RestartOutcome::Restarted { .. }),
        "{outcome:?}"
    );
    let answered = earlier.await.unwrap().unwrap();
    assert_eq!(answered, outcome);
}

#[tokio::test]
async fn a_newer_request_answers_a_request_whose_stop_never_arrived() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, reattach, mut stop) = wrapped_agent(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let in_place = AgentRestart {
        in_place: true,
        ..now()
    };
    let request = |restart: AgentRestart| {
        let (fixture, space) = (fixture.clone(), space.clone());
        tokio::spawn(async move {
            (fixture.agents)
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart)
                .await
        })
    };
    let earlier = request(in_place.clone());
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    let running = crate::protocol::Reattach {
        awaiting_restore: None,
        ..reattach
    };
    let mut stop = take_over(&fixture, &running).await;
    assert!(!recorded(&fixture).await[0].begun);

    let newer = request(in_place);
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    run_again(&fixture, &running.execution).await;
    let outcome = newer.await.unwrap().unwrap();
    assert!(
        matches!(outcome, RestartOutcome::Restarted { .. }),
        "{outcome:?}"
    );
    assert_eq!(earlier.await.unwrap().unwrap(), outcome);
}

/// The daemon's action on the superseded restart must let go of its claim
/// instead of waiting for the newer restart.
#[tokio::test]
async fn a_superseded_restart_hands_its_requests_over_and_releases_its_action() {
    let fixture = Arc::new(Fixture::new().await);
    let (older, newer) = (recorded_for("old"), recorded_for("other"));
    let (older, newer) = (
        older,
        Recorded {
            space_id: "elsewhere".into(),
            ..newer
        },
    );
    let generations = (fixture.agents.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &older.space_id)?;
            shoal_store::test_support::seeds::bare_space(tx, &newer.space_id)?;
            Ok((
                begin_recorded(tx, &older, None)?.generation,
                begin_recorded(tx, &newer, None)?.generation,
            ))
        })
        .await
        .unwrap();
    let answers = &fixture.agents.restarts.answers;
    let action = answers.wait(
        generations.0,
        super::answers::Waiter::Action(generations.0),
        None,
    );
    let request = answers.wait(generations.0, super::answers::Waiter::Request, None);

    let adopted = answers.supersede(generations.0);
    let error = action.await.unwrap().unwrap_err();
    assert!(
        error
            .downcast_ref::<super::answers::Undelivered>()
            .is_some(),
        "{error}"
    );
    answers.adopt(generations.1, adopted);
    answers.answer(generations.1, &super::answers::Answer::Ran(None));
    assert_eq!(request.await.unwrap().unwrap(), None);
}

#[tokio::test]
async fn a_restart_stop_never_reaches_a_wrapper_that_reconnected() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, reattach, _stop) = wrapped_agent(&fixture).await;
    let id = reattach.execution.clone();
    let connections = fixture.agents.executions().connections().await;
    let connection = connections.stop_channel(&id).unwrap().clone();
    drop(connections);
    let running = crate::protocol::Reattach {
        awaiting_restore: None,
        ..reattach
    };
    let stop = take_over(&fixture, &running).await;
    let restart = Recorded {
        space_id: workspace.id.clone(),
        execution: id.clone(),
        restart: now(),
        asked_by: None,
        begun: false,
    };
    (fixture.agents.store)
        .write(move |tx| begin_recorded(tx, &restart, None))
        .await
        .unwrap();

    let delivery = fixture
        .agents
        .stop_for_restart(&*fixture.daemon, &id, Default::default(), Some(&connection))
        .await;
    assert_eq!(
        delivery.unwrap(),
        crate::control::restart::Delivery::Reconnected
    );
    assert!(!*stop.borrow());
    let begun = fixture.agents.restart_attempt(&id).await;
    fixture
        .agents
        .restart_undelivered(&*fixture.daemon, &workspace.id, &id, begun)
        .await;
    assert!(!recorded(&fixture).await[0].begun);
}

/// The reset must never fall between a request's look at the kept restart and
/// its record.
#[tokio::test]
async fn an_undelivered_reset_waits_for_the_decision_on_the_space() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let deciding = (fixture.agents.claim_restart_decision(&workspace.id))
        .await
        .unwrap();
    let resetting = (fixture.agents).restart_undelivered(
        &*fixture.daemon,
        &workspace.id,
        &execution.plan.id,
        Some(begin_space_restart(&fixture, &workspace.id, &execution.plan.id).await),
    );
    tokio::pin!(resetting);
    tokio::select! {
        () = &mut resetting => panic!("reset while a decision claimed the space"),
        () = guard("a refused claim", fixture.agents.claims.refused.notified()) => {}
    }
    deciding.release().await.unwrap();
    resetting.await;
}

async fn begin_space_restart(
    fixture: &Fixture,
    space: &shoal_ids::space_ids::SpaceId,
    execution: &ExecutionId,
) -> record::Attempt {
    let restart = Recorded {
        space_id: space.clone(),
        execution: execution.clone(),
        restart: now(),
        asked_by: None,
        begun: false,
    };
    (fixture.agents.store)
        .write(move |tx| begin_recorded(tx, &restart, None))
        .await
        .unwrap()
}

#[tokio::test]
async fn an_undelivered_reset_leaves_a_restart_begun_since_alone() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let id = &execution.plan.id;
    let earlier = begin_space_restart(&fixture, &workspace.id, id).await;
    let failures = fixture.agents.restarts.failures.clone();
    let _ = (fixture.agents.store)
        .write(move |tx| record::fail(tx, earlier.generation, "ended", &failures))
        .await
        .unwrap();
    let _begun = begin_space_restart(&fixture, &workspace.id, id).await;

    (fixture.agents)
        .restart_undelivered(&*fixture.daemon, &workspace.id, id, Some(earlier))
        .await;
    assert!(recorded(&fixture).await[0].begun);
}

#[tokio::test]
async fn a_late_reset_leaves_the_restart_begun_again_alone() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let id = &execution.plan.id;
    let first = begin_space_restart(&fixture, &workspace.id, id).await;
    (fixture.agents)
        .restart_undelivered(&*fixture.daemon, &workspace.id, id, Some(first))
        .await;
    assert!(!recorded(&fixture).await[0].begun);
    let _ = (fixture.agents.store)
        .write(move |tx| record::begin(tx, first.generation, None))
        .await
        .unwrap();

    (fixture.agents)
        .restart_undelivered(&*fixture.daemon, &workspace.id, id, Some(first))
        .await;
    assert!(recorded(&fixture).await[0].begun);
}

async fn waits_for(fixture: &Fixture, space: &SpaceSelector, restart: AgentRestart) -> RestartWait {
    let outcome = (fixture.agents)
        .restart_outcome(&*fixture.daemon, Caller::root(), space, None, restart)
        .await
        .unwrap();
    match outcome {
        RestartOutcome::Waits { waits, .. } => waits,
        other => panic!("expected the restart pending: {other:?}"),
    }
}

fn fresh(prompt: &str) -> AgentRestart {
    AgentRestart {
        fresh: true,
        prompt: Some(prompt.into()),
        ..AgentRestart::default()
    }
}

#[tokio::test]
async fn a_restart_stops_an_idle_agent_at_once() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = fixture.idle_agent("claude", true).await;
    let restarting = tokio::spawn({
        let (fixture, space) = (fixture.clone(), SpaceSelector::id(&workspace.id));
        async move {
            let restart = AgentRestart::default();
            (fixture.agents)
                .restart_outcome(&*fixture.daemon, Caller::root(), &space, None, restart)
                .await
        }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    restarting.abort();
}

#[tokio::test]
async fn a_restart_of_an_agent_that_waits_for_input_stays_pending() {
    let fixture = Arc::new(Fixture::new().await);
    let (workspace, execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    (fixture.agents)
        .set_agent_state(&*fixture.daemon, &space, AgentState::Waiting, None, None)
        .await
        .unwrap();
    let waits = waits_for(&fixture, &space, AgentRestart::default()).await;
    assert_eq!(waits, RestartWait::Turn);
    let acted = (fixture.agents).act_on_restart(&*fixture.daemon, &workspace.id);
    assert!(!acted.await);
    assert!(!*execution.stop.borrow());
    assert_eq!(recorded(&fixture).await.len(), 1);
}

#[tokio::test]
async fn an_agent_that_reports_no_turn_ends_restarts_only_now() {
    let fixture = Fixture::new().await;
    fixture.configure("[agents.profiles.custom]\ncommand = ['sh']\nresume_command = ['sh']\n");
    let workspace = fixture.workspace("agents").await;
    let execution = (fixture.agents)
        .begin_execution(
            &*fixture.daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    track(&fixture, &workspace, &execution.plan.id, "custom", true).await;
    let reason = skipped_with(&fixture, &workspace, AgentRestart::default()).await;
    assert!(reason.contains("--now"), "{reason}");
    assert!(!*execution.stop.borrow());
    assert!(recorded(&fixture).await.is_empty());
}

#[tokio::test]
async fn a_newer_restart_drops_every_option_of_the_pending_one_and_returns_them() {
    let fixture = Fixture::new().await;
    let (workspace, _execution) = working(&fixture).await;
    let space = SpaceSelector::id(&workspace.id);
    let restart = |restart: AgentRestart| {
        (fixture.agents).restart_space(&*fixture.daemon, Caller::root(), &space, None, restart)
    };
    let first = restart(fresh("Check disk usage")).await.unwrap();
    assert_eq!(first.superseded, None);
    let newer = restart(AgentRestart::default()).await.unwrap();
    assert_eq!(newer.superseded, Some(fresh("Check disk usage")));
    let [kept] = &recorded(&fixture).await[..] else {
        panic!("expected one pending restart");
    };
    assert_eq!(kept.restart, AgentRestart::default());
}

#[tokio::test]
async fn a_turn_that_starts_first_leaves_the_restart_waiting() {
    let fixture = Fixture::new().await;
    let (workspace, execution) = working(&fixture).await;
    let request = |restart: AgentRestart| {
        let recorded = Recorded {
            space_id: workspace.id.clone(),
            execution: execution.plan.id.clone(),
            restart,
            asked_by: None,
            begun: false,
        };
        (fixture.agents.store).write(move |tx| {
            let answers = super::answers::Answers::default();
            let waiter = super::answers::Waiter::Request;
            let request = (&answers, waiter, Default::default());
            Ok(record::request(tx, &recorded, None, None, request)?.0)
        })
    };
    let waiting = request(AgentRestart::default()).await.unwrap();
    assert!(
        matches!(waiting, record::Taken::TurnStarted(_)),
        "{waiting:?}"
    );
    let now = request(now()).await.unwrap();
    assert!(matches!(now, record::Taken::Begun(..)), "{now:?}");
}

#[tokio::test]
async fn a_fresh_restart_settles_with_its_brief_saved_and_the_session_cleared() {
    use crate::execution::recovery::{Record, RecordExt as _, SavedValue, Stage};
    use crate::saved_agents::{cleared, rows};
    let fixture = Fixture::new().await;
    let restart = Recorded {
        restart: AgentRestart {
            now: true,
            ..fresh("Check disk usage")
        },
        ..recorded_for("old")
    };
    let brief = restart.restart.brief();
    let (saved, listed) = (fixture.agents.store)
        .write(move |tx| {
            let key = (&restart.space_id, &restart.execution);
            shoal_store::test_support::seeds::bare_space(tx, key.0)?;
            shoal_store::test_support::seeds::bare_execution(
                tx,
                "old",
                key.0,
                crate::state::ExecutionState::Running,
            )?;
            begin_recorded(tx, &restart, None)?;
            let agent = shoal_protocol::executions::TrackedAgent::named("claude");
            let record = Record {
                session: Some("conversation".into()),
                ..Record::new(&agent, None, Stage::Stopped, None)
            };
            let _ = rows::save_agent(tx, key, record, None, crate::time::UnixTime::now())?;
            let _ = record::settle(tx, key.1)?;
            let saved = rows::of_execution(&tx.state(), key.1).map(|(_, entry)| entry.value);
            Ok((saved, cleared::of_space(&tx.state(), key.0)))
        })
        .await
        .unwrap();
    let Some(SavedValue::Stopped(saved)) = saved else {
        panic!("expected the agent saved: {saved:?}");
    };
    assert_eq!(saved.session, None);
    assert_eq!(saved.restart, brief);
    let [listed] = &listed[..] else {
        panic!("expected the cleared session listed: {listed:?}");
    };
    assert_eq!(listed.session.as_str(), "conversation");
}
