use crate::config::permissions::PermissionChange;
use crate::control::Requested;
use crate::control::RestartWaits;
use crate::execution::recovery;
use crate::executions::ExecutionKind;
use crate::model::RunningAgent;
use crate::model::Workspace;
use crate::stand_in::Fixture;
use crate::state::AgentState;
use shoal_core::test_support::stalls::guard;
use shoal_daemon_base::callers::Caller;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::refusals::{self, Refusal};
use shoal_terminal::sessions::HostName;
use shoal_terminal::sessions::Origin;
use std::sync::Arc;
use std::time::Duration;

async fn workspace(fixture: &Arc<Fixture>) -> Workspace {
    fixture.workspace("agents").await
}

/// Ask to restart the agent of `workspace` that runs as `id`, `in_place`
/// with `change`, as a request the daemon took does.
async fn request(
    fixture: &Fixture,
    workspace: &Workspace,
    id: &ExecutionId,
    in_place: bool,
    change: Option<PermissionChange>,
) -> Requested {
    let recorded = crate::restarts::record::Recorded {
        space_id: workspace.id.clone(),
        execution: id.clone(),
        restart: crate::model::AgentRestart {
            in_place,
            change,
            ..Default::default()
        },
        asked_by: None,
        begun: false,
    };
    let request = (
        None,
        crate::restarts::answers::Waiter::Request,
        Default::default(),
    );
    (fixture
        .agents
        .request_restart(&*fixture.daemon, &recorded, None, request))
    .await
    .unwrap()
}

async fn track(
    fixture: &Arc<Fixture>,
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

#[tokio::test]
async fn agents_list_connected_agents_and_executions_whose_wrapper_is_gone() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
    let command = fixture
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
    let agent = fixture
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
    let gone = fixture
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
    track(&fixture, &workspace, &agent.plan.id, "claude", true).await;
    fixture
        .agents
        .detach_execution(&*fixture.daemon, &gone.plan.id)
        .await;
    // A report from the agent is its own state, unlike one from a command.
    fixture
        .agents
        .set_agent_state(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            AgentState::Idle,
            Some(agent.plan.id.clone()),
            None,
        )
        .await
        .unwrap();

    let mut agents = fixture.agents.running_agents().await.unwrap();
    agents.sort_by_key(|agent| agent.agent.is_none());
    assert_eq!(
        agents,
        [
            RunningAgent {
                execution: agent.plan.id.clone(),
                space_id: workspace.id.clone(),
                agent: Some("claude".into()),
                restorable: true,
                state: Some(AgentState::Idle),
                interrupted: false,
                origin: None,
                stopped: None,
                restarted_from: Vec::new(),
            },
            RunningAgent {
                execution: gone.plan.id.clone(),
                space_id: workspace.id.clone(),
                agent: None,
                restorable: false,
                state: None,
                interrupted: false,
                origin: None,
                stopped: None,
                restarted_from: Vec::new(),
            },
        ]
    );
    // A connected command is not an agent to restart.
    assert!(
        agents
            .iter()
            .all(|agent| agent.execution != command.plan.id)
    );
}

#[tokio::test]
async fn agents_are_listed_by_the_names_agent_selection_takes() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
    // Happy records its agents as `happy codex`; `--agent` spells it `happy-codex`.
    track(
        &fixture,
        &workspace,
        &execution.plan.id,
        "happy codex",
        true,
    )
    .await;
    let agents = fixture.agents.running_agents().await.unwrap();
    assert_eq!(
        agents[0].agent.as_ref().map(|agent| agent.name()),
        Some("happy-codex")
    );
}

#[tokio::test]
async fn restart_refuses_agents_it_cannot_restore_without_stopping_them() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
    let stopped = fixture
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
    track(&fixture, &workspace, &stopped.plan.id, "claude", true).await;
    fixture
        .agents
        .stop_for_overload(
            &*fixture.daemon,
            crate::overload::Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE),
        )
        .await;
    assert!(*stopped.stop.borrow());

    fixture
        .agents
        .restart_agent(&*fixture.daemon, &custom.plan.id, true, None)
        .await
        .unwrap_err();
    assert!(!*custom.stop.borrow());
    // A refused restart saves no handoff.
    assert!(fixture.agents.saved_record(&custom.plan.id).await.is_none());
    // The agent waits for its restore, which is no stop in progress.
    let refused = fixture
        .agents
        .restart_agent(&*fixture.daemon, &stopped.plan.id, true, None)
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("critical memory pressure"), "{refused}");
    assert!(!refused.contains("already stopping"), "{refused}");
    assert!(!fixture.agents.restart_requested(&stopped.plan.id).await);
    fixture
        .agents
        .restart_agent(&*fixture.daemon, &ExecutionId::from("unknown"), true, None)
        .await
        .unwrap_err();
}

#[tokio::test]
async fn a_restart_answers_once_the_agent_runs_again_or_with_why_not() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
    let place = Origin::created(HostName::Zmx, "agents".into());
    let execution = fixture
        .agents
        .begin_execution_placed(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            None,
            ExecutionKind::Command,
            Caller::root(),
            crate::executions::ExecutionRequest {
                place: Some(crate::places::ExecutionPlace {
                    origin: place.clone(),
                    agent: true,
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    track(&fixture, &workspace, &id, "claude", true).await;

    let restarting = tokio::spawn({
        let fixture = fixture.clone();
        let id = id.clone();
        async move {
            fixture
                .agents
                .restart_agent(&*fixture.daemon, &id, true, None)
                .await
        }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    assert!(fixture.agents.restart_requested(&id).await);
    // The handoff is saved before the stop reaches the wrapper.
    let handoff = fixture.agents.saved_record(&id).await.unwrap();
    assert_eq!(handoff.stage, Some(recovery::Stage::Stopping));
    assert_eq!(
        handoff.cause,
        Some(shoal_protocol::agent_ends::EndCause::Restart)
    );
    // A first start that registers only now is not the fixture agent, so
    // the wrapper still receives the restart's stop.
    fixture.agents.agent_started(&*fixture.daemon, &id).await;
    assert!(fixture.agents.restart_requested(&id).await);
    // The restore resumes the agent without the queue, and its start answers.
    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, &id, None)
            .await
            .unwrap()
    );
    assert!(!*stop.borrow_and_update());
    assert!(!fixture.agents.restart_requested(&id).await);
    assert!(fixture.agents.restarting(&id).await);
    fixture.agents.agent_started(&*fixture.daemon, &id).await;
    // It answers with the place of the wrapper that runs the agent.
    assert_eq!(restarting.await.unwrap().unwrap(), Some(place));
    assert!(!fixture.agents.restarting(&id).await);
    assert!(
        fixture
            .agents
            .notifications
            .list(false, 10)
            .await
            .unwrap()
            .is_empty()
    );

    let restarting = tokio::spawn({
        let fixture = fixture.clone();
        let id = id.clone();
        async move {
            fixture
                .agents
                .restart_agent(&*fixture.daemon, &id, true, None)
                .await
        }
    });
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    fixture
        .agents
        .fail_restart(&*fixture.daemon, &id, "cancelled".into())
        .await;
    let error = restarting.await.unwrap().unwrap_err();
    assert_eq!(format!("{error}"), "cancelled");
}

#[tokio::test]
async fn a_restart_waiting_for_processes_answers_at_once_and_still_resumes() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
        let fixture = fixture.clone();
        let id = id.clone();
        async move {
            fixture
                .agents
                .restart_agent(&*fixture.daemon, &id, true, None)
                .await
        }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();

    let issue = "unreadable live process environments (PID 7)";
    fixture
        .agents
        .notify_restore_waits(&*fixture.daemon, &id, issue)
        .await;
    let error = restarting.await.unwrap().unwrap_err();
    assert!(error.downcast_ref::<RestartWaits>().is_some());
    assert!(format!("{error}").contains(issue), "{error}");
    // The restart goes on, and its start no longer has a request to answer.
    assert!(fixture.agents.restart_requested(&id).await);
    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, &id, None)
            .await
            .unwrap()
    );
    fixture.agents.agent_started(&*fixture.daemon, &id).await;
    assert!(!fixture.agents.restarting(&id).await);
}

#[tokio::test]
async fn a_second_request_joins_the_restart_in_progress() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
    let first = tokio::spawn({
        let fixture = fixture.clone();
        let id = id.clone();
        async move {
            fixture
                .agents
                .restart_agent(&*fixture.daemon, &id, true, None)
                .await
        }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    // Registered before the agent starts again, which answers it.
    let second = (request(&fixture, &workspace, &id, true, None).await)
        .answers()
        .unwrap();
    // The agent's start answers both, and leaves it running.
    assert!(
        fixture
            .agents
            .resume_agent_execution(&*fixture.daemon, &id, None)
            .await
            .unwrap()
    );
    fixture.agents.agent_started(&*fixture.daemon, &id).await;
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    assert!(!fixture.agents.restarting(&id).await);
}

#[tokio::test]
async fn a_failed_restart_answers_with_why() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
    let failed = (request(&fixture, &workspace, &id, true, None).await)
        .answers()
        .unwrap();
    fixture
        .agents
        .fail_restart(&*fixture.daemon, &id, "automatic restore failed".into())
        .await;
    let error = failed.await.unwrap().unwrap_err();
    assert_eq!(format!("{error}"), "automatic restore failed");
    assert!(!fixture.agents.restarting(&id).await);
}

#[tokio::test]
async fn a_cancelled_restart_answers_that_it_was() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
    let cancelled = (request(&fixture, &workspace, &id, true, None).await)
        .answers()
        .unwrap();
    let connections = fixture.agents.executions().connections().await;
    let stop = crate::executions::StopRequest::manual();
    (fixture
        .agents
        .request_stop(&*fixture.daemon, &connections, &id, &stop))
    .await
    .unwrap();
    drop(connections);
    let error = cancelled.await.unwrap().unwrap_err();
    assert!(format!("{error}").contains("cancelled"), "{error}");
    assert!(!fixture.agents.restarting(&id).await);
}

#[tokio::test]
async fn a_request_joining_a_waiting_restart_is_answered_with_what_it_waits_for_now() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
        let fixture = fixture.clone();
        let id = id.clone();
        async move {
            fixture
                .agents
                .restart_agent(&*fixture.daemon, &id, true, None)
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
    restarting.await.unwrap().unwrap_err();
    // Other processes keep it waiting now.
    fixture
        .agents
        .restart_waits(&*fixture.daemon, &id, "PID 8 survives")
        .await;

    let error = fixture
        .agents
        .restart_agent(&*fixture.daemon, &id, true, None)
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<RestartWaits>().is_some());
    assert!(format!("{error}").contains("PID 8 survives"), "{error}");
    assert!(fixture.agents.restart_requested(&id).await);
}

#[tokio::test]
async fn a_newer_request_joins_the_restart_until_it_settles_merging_its_change() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
    let change = |assignments: &[&str]| {
        let changes: Vec<_> = (assignments.iter())
            .map(|assignment| PermissionChange::assigned(assignment).unwrap())
            .collect();
        Some(PermissionChange::combined(&changes))
    };
    let first = change(&["push=propose", "issue_open=propose"]);
    request(&fixture, &workspace, &id, false, first).await;
    // The newer request wins on a key both set, and on how it restarts.
    let joined = request(&fixture, &workspace, &id, true, change(&["push=direct"]));
    assert!(matches!(joined.await, Requested::Answers(_)));
    let merged = change(&["issue_open=propose", "push=direct"]);
    assert_eq!(fixture.agents.restart_change(&id).await, merged);
    // Once the wrapper settled it, a newer request waits for the agent to run.
    let settled = fixture
        .agents
        .settle_restart(&*fixture.daemon, &id)
        .await
        .unwrap();
    assert_eq!(settled, (true, merged));
    let later = request(&fixture, &workspace, &id, false, None).await;
    assert!(matches!(later, Requested::Settled(_)));
}

#[tokio::test]
async fn a_restarted_reviewer_is_told_to_continue_its_review_once_it_stopped() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
    let message = "Continue review1.".to_owned();
    (fixture.recorded.pending_reviews.lock().unwrap())
        .insert(workspace.id.clone(), message.clone());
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
    let id = &execution.plan.id;
    track(&fixture, &workspace, id, "claude", true).await;
    let unread = || async {
        let unread = fixture.agents.unread_messages(&workspace.id).await.unwrap();
        let messages = unread.alerts.into_iter().map(|alert| alert.message);
        (unread.wakes, messages.collect::<Vec<_>>())
    };
    request(&fixture, &workspace, id, false, None).await;
    assert_eq!(unread().await, (false, Vec::new()), "it still runs");
    fixture
        .agents
        .settle_restart(&*fixture.daemon, id)
        .await
        .unwrap();
    assert_eq!(unread().await, (true, vec![message]));
}

/// Hand the restart of the agent `id` runs over to a new wrapper, as its
/// wrapper does once the agent's processes stopped, and end its execution.
/// Returns the pending restart.
async fn hand_over(
    fixture: &Arc<Fixture>,
    workspace: &Workspace,
    execution: &crate::executions::StartedExecution,
) -> tokio::task::JoinHandle<anyhow::Result<Option<Origin>>> {
    let id = &execution.plan.id;
    track(fixture, workspace, id, "claude", true).await;
    let restarting = tokio::spawn({
        let (agents, id) = (fixture.agents.clone(), id.to_owned());
        let daemon = fixture.daemon.clone();
        async move { agents.restart_agent(&*daemon, &id, false, None).await }
    });
    let mut stop = execution.stop.clone();
    guard("the stop request", stop.wait_for(|stopping| *stopping))
        .await
        .unwrap();
    let (in_place, change) = fixture
        .agents
        .settle_restart(&*fixture.daemon, id)
        .await
        .unwrap();
    assert!(!in_place);
    fixture
        .agents
        .hand_over_restart(&*fixture.daemon, id, change)
        .await
        .unwrap();
    // A stop sees the restart before the execution's record goes, so no
    // moment shows it neither.
    let renewing = (fixture.agents.store)
        .read(|db| crate::restarts::record::renewing_spaces(db.state()))
        .await
        .unwrap();
    assert!(renewing.contains(&workspace.id), "{renewing:?}");
    let command = ExecutionKind::Command;
    let complete = (fixture.agents)
        .finish_execution(&*fixture.daemon, id.to_owned(), command, Some(0))
        .await
        .unwrap();
    assert!(complete);
    restarting
}

/// How the restart `restarting` ended; the limit is a hang guard only.
async fn answered(
    restarting: tokio::task::JoinHandle<anyhow::Result<Option<Origin>>>,
) -> anyhow::Result<Option<Origin>> {
    guard("the restart's answer", restarting).await.unwrap()
}

/// The restores waiting in the agent queue for `execution`.
async fn restores_of(fixture: &Fixture, execution: &str) -> usize {
    let entries = fixture
        .agents
        .queue_entries(&*fixture.daemon)
        .await
        .unwrap();
    entries
        .iter()
        .filter(|entry| entry.execution.as_ref().map(ExecutionId::as_str) == Some(execution))
        .count()
}

/// A stop cancels a restart between its wrappers, whether it comes before
/// the restart records the new wrapper's start or after, and leaves the
/// agent's record for `shoal resume`.
#[tokio::test]
async fn a_stop_cancels_a_restart_between_its_wrappers() {
    let fixture = Arc::new(Fixture::new().await);
    let daemon = &*fixture.daemon;
    let workspace = workspace(&fixture).await;
    let space = fixture.space(&workspace.id);
    let begin = || {
        (fixture.agents).begin_execution(
            daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
    };
    let first = begin().await.unwrap();
    let before = first.plan.id.clone();

    let restarting = hand_over(&fixture, &workspace, &first).await;
    // `shoal stop --all` selects the workspace, though no execution or
    // queue entry runs or starts the agent now.
    let cancel = crate::protocol::QueuedLaunches::Cancel;
    let targets = fixture.agents.stop_targets(daemon, cancel).await.unwrap();
    assert!(targets.iter().any(|target| target.id == workspace.id));
    (fixture.agents.cancel_stopped_restores(
        daemon,
        &workspace.id,
        &shoal_protocol::agent_ends::EndCause::UserStop,
    ))
    .await
    .unwrap();
    let error = answered(restarting).await.unwrap_err();
    assert!(format!("{error}").contains("cancelled"), "{error}");
    (fixture
        .agents
        .restart_in_new_wrapper(daemon, &space, &before, true))
    .await;
    assert_eq!(restores_of(&fixture, before.as_str()).await, 0);

    let second = begin().await.unwrap();
    let after = second.plan.id.clone();
    let restarting = hand_over(&fixture, &workspace, &second).await;
    (fixture
        .agents
        .restart_in_new_wrapper(daemon, &space, &after, true))
    .await;
    assert_eq!(restores_of(&fixture, after.as_str()).await, 1);
    (fixture.agents.cancel_stopped_restores(
        daemon,
        &workspace.id,
        &shoal_protocol::agent_ends::EndCause::UserStop,
    ))
    .await
    .unwrap();
    let error = answered(restarting).await.unwrap_err();
    assert!(format!("{error}").contains("cancelled"), "{error}");
    assert_eq!(restores_of(&fixture, after.as_str()).await, 0);

    for id in [&before, &after] {
        assert!(fixture.agents.saved_record(id).await.is_some());
    }
}

/// A wrapper whose end the daemon could not verify may reattach, so its
/// restart keeps its options for it.
#[tokio::test]
async fn an_unverified_end_keeps_the_restart_for_the_wrapper_that_reattaches() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
    let change = Some(PermissionChange::assigned("push=direct").unwrap());
    let _answer = request(&fixture, &workspace, &id, true, change.clone()).await;
    let issue = Some("PID 7 survives".to_owned());
    let command = ExecutionKind::Command;
    let connections = fixture.agents.executions.connections().await;
    let completed = (fixture.agents)
        .record_execution_completion(&id, command, Some(0), issue)
        .await
        .unwrap();
    fixture
        .agents
        .follow_completion(&*fixture.daemon, &id, connections, completed)
        .await;
    let kept = fixture.agents.restart_under_way(&id).await.unwrap();
    assert_eq!(kept.restart.change, change);
    assert!(kept.restart.in_place);
}

/// A wrapper that reattaches still waiting to restore the agent never
/// received the resume the restart recorded, so the restart settles again
/// with its options and still answers its request.
#[tokio::test]
async fn a_resume_that_never_reached_the_wrapper_settles_the_restart_again() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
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
    let change = Some(PermissionChange::assigned("push=direct").unwrap());
    let answer = (request(&fixture, &workspace, &id, true, change.clone()).await)
        .answers()
        .unwrap();
    fixture
        .agents
        .settle_restart(&*fixture.daemon, &id)
        .await
        .unwrap();
    let resumed = fixture
        .agents
        .resume_agent_execution(&*fixture.daemon, &id, None);
    assert!(resumed.await.unwrap());

    fixture
        .agents
        .continue_reattached_restart(&*fixture.daemon, &id)
        .await;
    let settled = fixture.agents.restart_under_way(&id).await.unwrap();
    assert_eq!(settled.state, crate::restarts::steps::RestartState::Settled);
    assert_eq!(
        fixture
            .agents
            .settle_restart(&*fixture.daemon, &id)
            .await
            .unwrap(),
        (true, change)
    );
    let resumed = fixture
        .agents
        .resume_agent_execution(&*fixture.daemon, &id, None);
    assert!(resumed.await.unwrap());
    fixture.agents.agent_started(&*fixture.daemon, &id).await;
    crate::restarts::answers::restarted(answer).await.unwrap();
}

/// A restart whose wrapper finished for a new one, but whose end the daemon
/// could not verify, stays for that wrapper's report or reconciliation.
#[tokio::test]
async fn a_hand_over_whose_end_is_unverified_keeps_the_restart() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
    let space = fixture.space(&workspace.id);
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
    let _answer = request(&fixture, &workspace, &id, false, None).await;
    let (_, change) = fixture
        .agents
        .settle_restart(&*fixture.daemon, &id)
        .await
        .unwrap();
    fixture
        .agents
        .hand_over_restart(&*fixture.daemon, &id, change)
        .await
        .unwrap();

    (fixture
        .agents
        .restart_in_new_wrapper(&*fixture.daemon, &space, &id, false))
    .await;
    assert!(fixture.agents.restart_continues_elsewhere(&id).await);
}

/// A request for an agent between its wrappers is kept for later: the
/// restart under way, which a new wrapper carries on, settled already.
#[tokio::test]
async fn a_request_between_wrappers_is_kept_for_the_agent_the_new_one_runs() {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
    let first = fixture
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
    let _restarting = hand_over(&fixture, &workspace, &first).await;

    let newer = tokio::spawn({
        let (fixture, space) = (fixture.clone(), SpaceSelector::id(&workspace.id));
        async move {
            (fixture.agents)
                .restart_space(
                    &*fixture.daemon,
                    Caller::root(),
                    &space,
                    None,
                    Default::default(),
                )
                .await
        }
    });
    let kept = || {
        let id = workspace.id.clone();
        (fixture.agents.store).read(move |db| crate::restarts::record::current(db.state(), &id))
    };
    while kept().await.unwrap().is_none() {
        assert!(!newer.is_finished(), "{:?}", newer.await);
        tokio::task::yield_now().await;
    }
    newer.abort();
}

/// The new wrapper's queue entry and the restart's record of it are written
/// in one transaction: a start the record refuses, as another start
/// carries the restart on, queues nothing.
#[tokio::test]
async fn a_new_wrapper_is_queued_only_with_the_start_its_restart_records() {
    let fixture = Arc::new(Fixture::new().await);
    let daemon = &*fixture.daemon;
    let workspace = workspace(&fixture).await;
    let space = fixture.space(&workspace.id);
    let first = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = first.plan.id.clone();
    let _restarting = hand_over(&fixture, &workspace, &first).await;
    let (execution, other) = (
        id.clone(),
        shoal_ids::queue_entry_ids::QueueEntryId::generate(),
    );
    let _ = (fixture.agents.store)
        .write(move |tx| {
            let starts = crate::restarts::decide::Event::Starts(&other);
            crate::restarts::record::step(tx, &execution, &starts)
        })
        .await
        .unwrap();

    (fixture
        .agents
        .restart_in_new_wrapper(daemon, &space, &id, true))
    .await;
    assert_eq!(restores_of(&fixture, id.as_str()).await, 0);
    assert!(fixture.agents.restart_continues_elsewhere(&id).await);
}

/// Two paths start the new wrapper of one restart, as the finishing
/// connection and a starting daemon may: the second finds the first's
/// start recorded and queues nothing, and the restart goes on.
#[tokio::test]
async fn a_second_start_of_a_new_wrapper_leaves_the_first() {
    let fixture = Arc::new(Fixture::new().await);
    let daemon = &*fixture.daemon;
    let workspace = workspace(&fixture).await;
    let space = fixture.space(&workspace.id);
    let first = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = first.plan.id.clone();
    let _restarting = hand_over(&fixture, &workspace, &first).await;

    for _ in 0..2 {
        (fixture
            .agents
            .restart_in_new_wrapper(daemon, &space, &id, true))
        .await;
    }
    assert_eq!(restores_of(&fixture, id.as_str()).await, 1);
    assert!(fixture.agents.restart_continues_elsewhere(&id).await);
}

/// A restart's new wrapper registers its agent only once no request
/// decides on the space's restarts, so a decision never sees the new agent
/// before its restart follows it.
/// A new wrapper's registration of the agent of `workspace`, whose restart
/// in that new wrapper started from the queue: the new execution and the
/// queue entry that started it.
async fn renewing(fixture: &Arc<Fixture>, workspace: &Workspace) -> (ExecutionId, QueueEntryId) {
    let daemon = &*fixture.daemon;
    let space = fixture.space(&workspace.id);
    let begin = || {
        (fixture.agents).begin_execution(
            daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
    };
    let first = begin().await.unwrap();
    let _restarting = hand_over(fixture, workspace, &first).await;
    (fixture
        .agents
        .restart_in_new_wrapper(daemon, &space, &first.plan.id, true))
    .await;
    let renewals = (fixture.agents.store)
        .read(|db| crate::restarts::record::renewals(db.state()))
        .await
        .unwrap();
    let entry = renewals[0].entry.clone().unwrap();
    (begin().await.unwrap().plan.id, entry)
}

#[tokio::test]
async fn a_new_wrapper_registers_between_restart_decisions() {
    let fixture = Arc::new(Fixture::new().await);
    let daemon = &*fixture.daemon;
    let workspace = workspace(&fixture).await;
    let space = fixture.space(&workspace.id);
    let (id, entry) = renewing(&fixture, &workspace).await;
    let deciding = (fixture.agents.claim_restart_decision(&workspace.id))
        .await
        .unwrap();

    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    let tracking =
        (fixture.agents).track_registered_agent(daemon, &space, (&id, &agent, true), Some(&entry));
    tokio::pin!(tracking);
    tokio::select! {
        _ = &mut tracking => panic!("registered while a decision claimed the space"),
        () = guard("a refused claim", fixture.agents.claims.refused.notified()) => {}
    }
    assert!(!fixture.agents.restarting(&id).await);
    deciding.release().await.unwrap();
    tracking.await.unwrap();
    let under_way = fixture.agents.restart_under_way(&id).await.unwrap();
    assert_eq!(
        under_way.state,
        crate::restarts::steps::RestartState::Resumed
    );
}

/// The kinds of the state records that tracking a new wrapper's agent
/// writes as it continues the restart.
async fn kinds_a_renewed_agent_writes() -> &'static [&'static str] {
    let fixture = Arc::new(Fixture::new().await);
    let workspace = workspace(&fixture).await;
    let space = fixture.space(&workspace.id);
    let (id, entry) = renewing(&fixture, &workspace).await;
    let store = &fixture.agents.store;
    let before = store.read(|db| shoal_store::log::last_sequence(db)).await;
    let before = before.unwrap();
    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    let tracked = (&id, &agent, true);
    (fixture.agents)
        .track_registered_agent(&*fixture.daemon, &space, tracked, Some(&entry))
        .await
        .unwrap();
    let kinds = store.read(move |db| refusals::kinds_changed_after(db, before));
    let kinds = kinds.await.unwrap().into_iter();
    kinds.map(|kind| &*kind.leak()).collect::<Vec<_>>().leak()
}

#[tokio::test]
async fn a_refused_write_continues_no_restart_without_its_agent() {
    let kinds = kinds_a_renewed_agent_writes().await;
    assert!(kinds.contains(&"agent_queue"), "{kinds:?}");
    for kind in kinds {
        let fixture = Arc::new(Fixture::new().await);
        let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
        let workspace = workspace(&fixture).await;
        let space = fixture.space(&workspace.id);
        let (id, entry) = renewing(&fixture, &workspace).await;
        let refusal = Refusal::of(std::slice::from_ref(kind), "disk full");
        refusal.impose_in(&agents.store).await.unwrap();
        let agent = shoal_protocol::executions::TrackedAgent::named("claude");
        let tracked = (&id, &agent, true);
        let tracking = agents.track_registered_agent(daemon, &space, tracked, Some(&entry));
        let tracked = tracking.await;
        refusals::lift_in(&agents.store).await.unwrap();

        let runs = agents.executions.with_agent(&id, |_| ()).await.is_some();
        let starting = agents.queue_entry_starting(&entry).await.unwrap();
        let continued = agents.restarting(&id).await;
        match tracked {
            Ok(_) => assert!(runs && continued && !starting, "{kind}"),
            Err(error) => {
                assert!(
                    format!("{error:#}").contains("disk full"),
                    "{kind}: {error:#}"
                );
                assert!(!runs && !continued && starting, "{kind}");
            }
        }
    }
}

#[tokio::test]
async fn a_failed_new_wrapper_start_answers_its_restart_with_the_start_error_before_dispatch() {
    let fixture = Arc::new(Fixture::new().await);
    let daemon = &*fixture.daemon;
    let workspace = workspace(&fixture).await;
    let space = fixture.space(&workspace.id);
    let execution = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let restarting = hand_over(&fixture, &workspace, &execution).await;
    (fixture.agents)
        .restart_in_new_wrapper(daemon, &space, &execution.plan.id, true)
        .await;
    let renewals = (fixture.agents.store)
        .read(|db| crate::restarts::record::renewals(db.state()))
        .await
        .unwrap();
    let entry = renewals[0].entry.clone().unwrap();
    let alerting = fixture.agents.alerting().await;
    let failed = (fixture.agents.store)
        .write(move |tx| {
            crate::queue::failures::fail_start(tx, &alerting, &entry, "no terminal host")
        })
        .await
        .unwrap();
    fixture.agents.fail_lost_renewals(daemon).await.unwrap();
    fixture.agents.follow_up(daemon, failed).await;
    let error = answered(restarting).await.unwrap_err();
    assert_eq!(format!("{error}"), "no terminal host");
}
