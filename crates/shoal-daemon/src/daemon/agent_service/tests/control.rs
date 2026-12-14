use crate::daemon::agents::*;
use crate::daemon::scope::Caller;
use crate::daemon::{
    executions::ExecutionKind,
    test_support::{install_test_script, manager, repository},
    workspace_files::Attacher,
};
use crate::model::PortRequest;
use crate::model::Protection;
use crate::model::Space;
use crate::{daemon::notifications::AlertKind, state::WorkspaceState};
use futures_util::FutureExt;
use shoal_agents::executions::decide::exit::{AgentEnd, EndKind, ProtectionEnd};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::assignments::Done;
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;
use std::time::Duration;

/// An agent's own exit with `code`, its processes proven stopped when
/// `complete`.
fn exited(code: Option<i32>, complete: bool) -> AgentEnd {
    AgentEnd {
        kind: EndKind::Exited { code },
        code,
        complete,
        oom_kills: 0,
        stop: None,
    }
}

#[tokio::test]
async fn agent_exit_hook_reports_disconnects_and_skips_removing_workspaces() {
    use std::fs;
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    let hook = workspace.path.join("exited");
    install_test_script(
        &hook,
        "#!/bin/sh\nprintf '%s|%s|%s\\n' \"$SHOAL_AGENT\" \"$SHOAL_AGENT_EXIT_CODE\" \"$SHOAL_AGENT_EXIT_COMPLETE\" >> exits\n",
    );
    manager
        .write_local_config(
            &repo.id,
            Some(format!("hooks.post_agent_exit = '{}'\n", hook.display())),
        )
        .await
        .unwrap();
    let cleanup_woken = manager.signals.cleanup_woken();
    let execution = ExecutionId::generate();
    let space = Space::from(workspace.clone());
    manager
        .agents
        .notify_agent_exit(
            &*manager,
            (&space, &execution),
            &"helper".into(),
            &exited(None, false),
            false,
        )
        .await;
    manager
        .agents
        .post_agent_exit(
            &*manager,
            &Space::from(workspace.clone()),
            &"helper".into(),
            None,
            false,
        )
        .await;
    assert!(cleanup_woken.now_or_never().is_some());
    assert_eq!(
        fs::read_to_string(workspace.path.join("exits")).unwrap(),
        "helper||false\n"
    );
    assert!(
        manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_none()
    );
    let _held = manager
        .spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Removing)
        .await
        .unwrap();
    manager
        .agents
        .notify_agent_exit(
            &*manager,
            (&space, &execution),
            &"helper".into(),
            &exited(Some(143), true),
            false,
        )
        .await;
    manager
        .agents
        .post_agent_exit(
            &*manager,
            &Space::from(workspace.clone()),
            &"helper".into(),
            Some(143),
            true,
        )
        .await;
    assert_eq!(
        fs::read_to_string(workspace.path.join("exits")).unwrap(),
        "helper||false\n"
    );
    let events = manager.notifications.list(false, 10).await.unwrap();
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| event.kind == AlertKind::AgentExited)
    );
}

#[tokio::test]
async fn a_chats_agent_exit_hook_runs_where_it_works_and_skips_a_removal() {
    use std::fs;
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let exits = root.path().join("exits");
    let hook = root.path().join("exited");
    let script = format!(
        "#!/bin/sh\nprintf '%s|%s|%s|%s\\n' \"$(pwd -P)\" \"$SHOAL_AGENT\" \"$SHOAL_AGENT_EXIT_CODE\" \"$GREETING\" >> '{}'\n",
        exits.display()
    );
    install_test_script(&hook, &script);
    let config = format!(
        "hooks.post_agent_exit = '{}'\n[env]\nGREETING = 'hello'\n",
        hook.display()
    );
    (manager.write_local_config(&repo.id, Some(config)))
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    let space = chat.clone();
    (manager
        .agents
        .post_agent_exit(&*manager, &space, &"claude".into(), Some(0), true))
    .await;
    let workdir = fs::canonicalize(chat.workdir.path()).unwrap();
    let ran = format!("{}|claude|0|hello\n", workdir.display());
    assert_eq!(fs::read_to_string(&exits).unwrap(), ran);

    let _removal = manager.spaces.space_removals.reserve(&chat.id).unwrap();
    (manager
        .agents
        .post_agent_exit(&*manager, &space, &"claude".into(), Some(0), true))
    .await;
    assert_eq!(fs::read_to_string(&exits).unwrap(), ran);
}

#[tokio::test]
async fn a_chat_without_a_repository_runs_its_hooks_with_the_global_env() {
    let (root, manager) = manager().await;
    let exits = root.path().join("exits");
    let hook = root.path().join("exited");
    let script = format!(
        "#!/bin/sh\nprintf '%s|%s\\n' \"$GREETING\" \"${{SESSION-unset}}\" >> '{}'\n",
        exits.display()
    );
    install_test_script(&hook, &script);
    let config = format!(
        "hooks.post_agent_exit = '{}'\n[env]\nGREETING = 'hello'\nSESSION = '{{workspace}}'\n",
        hook.display()
    );
    crate::daemon::test_support::configure(&manager, &config).await;
    let chat = crate::daemon::test_support::chat(&manager, "master", "chat", None, None).await;

    let space = chat.clone();
    (manager
        .agents
        .post_agent_exit(&*manager, &space, &"claude".into(), Some(0), true))
    .await;

    assert_eq!(std::fs::read_to_string(&exits).unwrap(), "hello|unset\n");
}

#[tokio::test]
async fn agent_exit_wakes_cleanup_for_completed_workspace() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    let execution = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done {
                cleanup: true,
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap();
    assert!(manager.signals.cleanup_woken().now_or_never().is_some());
    let complete = manager
        .agents
        .finish_execution(
            &*manager,
            execution.plan.id,
            ExecutionKind::Command,
            Some(0),
        )
        .await
        .unwrap();
    assert!(complete);
    manager
        .agents
        .post_agent_exit(
            &*manager,
            &Space::from(workspace.clone()),
            &"helper".into(),
            Some(0),
            complete,
        )
        .await;
    assert!(manager.signals.cleanup_woken().now_or_never().is_some());
    crate::daemon::cleanup::sweep(&manager, &mut Default::default())
        .await
        .unwrap();
    assert!(!workspace.path.exists());
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_err());
}

#[tokio::test]
async fn overload_notifications_explain_recovery_policy_and_missing_records() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    for (recover, enabled, expected) in [
        (false, true, "resume_command"),
        (true, false, "disabled"),
        (true, true, "healthy"),
    ] {
        let mut config = crate::config::Config::default();
        config.machine.overload.recovery.enabled = enabled;
        manager.publish_config(config);
        let execution = manager
            .agents
            .begin_execution(
                &*manager,
                workspace.id.as_str(),
                None,
                ExecutionKind::Command,
                Caller::root(),
            )
            .await
            .unwrap();
        let id = &execution.plan.id;
        manager
            .agents
            .track_agent(
                &*manager,
                id,
                &shoal_protocol::executions::TrackedAgent::named("codex"),
                &workspace.id,
                &workspace.name,
                recover,
                Duration::ZERO,
            )
            .await;
        assert!(
            manager
                .agents
                .stop_for_overload(
                    &*manager,
                    crate::daemon::overload::Pressure::Memory(
                        shoal_protocol::test_support::pressure::IN_USE
                    )
                )
                .await
        );
        let record = manager.agents.saved_record(id).await.unwrap();
        assert_eq!(record.agent, "codex");
        assert_eq!(
            record.cause,
            Some(shoal_protocol::agent_ends::EndCause::Pressure {
                load: shoal_protocol::agent_ends::Load::Memory,
                reading: Some(shoal_protocol::test_support::pressure::IN_USE),
            })
        );
        assert_eq!(
            record.stage,
            Some(crate::execution::recovery::Stage::Stopping)
        );
        assert!(record.for_load);
        (manager
            .agents
            .forget_saved_for_test(&*manager, std::slice::from_ref(id)))
        .await
        .unwrap();
        let events = manager.notifications.list(false, 1).await.unwrap();
        assert!(
            events[0].message.contains(expected),
            "{}",
            events[0].message
        );
        assert!(
            events[0].message.contains(&format!(
                "shoal resume {} --execution {id}",
                Selector::from(workspace.number)
            )),
            "{}",
            events[0].message
        );
        assert_eq!(
            manager.agents.agent_overload(id).await,
            Some(Protection::load(crate::daemon::overload::Pressure::Memory(
                shoal_protocol::test_support::pressure::IN_USE
            )))
        );
        let end = AgentEnd {
            stop: Some(ProtectionEnd {
                cause: crate::daemon::overload::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE,
                )
                .cause(),
                restore_cancelled: None,
                recovery_record: false,
            }),
            ..exited(Some(143), false)
        };
        let space = Space::from(workspace.clone());
        manager
            .agents
            .notify_agent_exit(&*manager, (&space, id), &"codex".into(), &end, false)
            .await;
        let events = manager.notifications.list(false, 1).await.unwrap();
        assert!(
            events[0].message.contains("critical memory pressure"),
            "{}",
            events[0].message
        );
        assert!(
            events[0].message.contains("recovery record unavailable"),
            "{}",
            events[0].message
        );
        manager
            .agents
            .finish_execution(&*manager, id.clone(), ExecutionKind::Command, Some(143))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn inspection_and_agent_list_report_an_agent_awaiting_its_restore() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    let execution = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = &execution.plan.id;
    manager
        .agents
        .track_agent(
            &*manager,
            id,
            &shoal_protocol::executions::TrackedAgent::named("codex"),
            &workspace.id,
            &workspace.name,
            true,
            Duration::ZERO,
        )
        .await;
    let stopped = || async {
        let inspection = manager
            .spaces
            .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap();
        let listed = manager.agents.running_agents().await.unwrap();
        (
            inspection.executions[0].stopped.clone(),
            listed[0].stopped.clone(),
        )
    };
    assert_eq!(stopped().await, (None, None));

    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                crate::daemon::overload::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    let protection = Some(Protection::load(crate::daemon::overload::Pressure::Memory(
        shoal_protocol::test_support::pressure::IN_USE,
    )));
    assert_eq!(stopped().await, (protection.clone(), protection));
    manager
        .agents
        .finish_execution(&*manager, id.clone(), ExecutionKind::Command, Some(143))
        .await
        .unwrap();
}

#[tokio::test]
async fn overload_stops_only_one_agent_and_preserves_work_and_leases() {
    let (_root, manager) = manager().await;
    let repo = repository(_root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    manager
        .leases
        .acquire_port(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            "web".into(),
            PortRequest::default(),
            Caller::root(),
        )
        .await
        .unwrap();
    std::fs::write(workspace.path.join("unfinished"), "work in progress").unwrap();
    let command = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let first = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let second = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    manager
        .agents
        .track_agent(
            &*manager,
            &second.plan.id,
            &shoal_protocol::executions::TrackedAgent::named("second"),
            &workspace.id,
            &workspace.name,
            false,
            Duration::ZERO,
        )
        .await;
    // Reattached after a restart, the first agent keeps its earlier launch.
    manager
        .agents
        .track_agent(
            &*manager,
            &first.plan.id,
            &shoal_protocol::executions::TrackedAgent::named("first"),
            &workspace.id,
            &workspace.name,
            false,
            Duration::from_secs(3600),
        )
        .await;
    assert!(
        manager
            .agents
            .stop_for_overload(
                &*manager,
                crate::daemon::overload::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    assert!(*second.stop.borrow());
    assert!(!*first.stop.borrow());
    assert!(!*command.stop.borrow());
    let retained = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert_eq!(retained.workspace.state, workspace.state);
    assert_eq!(retained.ports.len(), 1);
    assert_eq!(retained.executions.len(), 3);
    assert_eq!(
        std::fs::read_to_string(workspace.path.join("unfinished")).unwrap(),
        "work in progress"
    );
    let notifications = manager.notifications.list(false, 10).await.unwrap();
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].kind, AlertKind::AgentStopped);
    assert!(
        notifications[0]
            .message
            .contains("second: critical memory pressure"),
        "{}",
        notifications[0].message
    );
    // Already stopping and disconnected agents cannot be selected again.
    drop(first.stop);
    assert!(
        !manager
            .agents
            .stop_for_overload(
                &*manager,
                crate::daemon::overload::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
    manager
        .agents
        .finish_execution(&*manager, second.plan.id, ExecutionKind::Command, Some(1))
        .await
        .unwrap();
    assert_eq!(
        manager
            .agents
            .executions()
            .with_agents(|agents| agents.len())
            .await,
        1
    );
}

#[tokio::test]
async fn overload_stops_the_lowest_rank_first_and_idle_agents_first_within_it() {
    use crate::state::AgentState;
    let (_root, manager) = manager().await;
    let repo = repository(_root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut agents = Vec::new();
    for (name, state, idle_for) in [
        ("working", AgentState::Working, 0),
        ("idle-longest", AgentState::Idle, 120),
        ("idle", AgentState::Idle, 60),
    ] {
        let workspace = manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
        let execution = manager
            .agents
            .begin_execution(
                &*manager,
                workspace.id.as_str(),
                None,
                ExecutionKind::Command,
                Caller::root(),
            )
            .await
            .unwrap();
        manager
            .agents
            .track_agent(
                &*manager,
                &execution.plan.id,
                &shoal_protocol::executions::TrackedAgent::named(name),
                &workspace.id,
                &workspace.name,
                false,
                Duration::ZERO,
            )
            .await;
        manager
            .agents
            .set_agent_state(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                state,
                Some(execution.plan.id.clone()),
                None,
            )
            .await
            .unwrap();
        let id = workspace.id.clone();
        manager
            .store
            .write(move |db| {
                let by = std::time::Duration::from_secs(idle_for);
                shoal_agents::turn_state::store::backdate(db, &id, by);
                Ok(())
            })
            .await
            .unwrap();
        agents.push((workspace, execution));
    }
    // The agent idle longest ranks higher, so it goes after the working one.
    manager
        .spaces
        .set_space(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&agents[1].0.id),
            shoal_protocol::protocol::SpaceChange::priority(
                shoal_protocol::priority::Priority::URGENT,
            ),
        )
        .await
        .unwrap();
    // The working agent started last, so the newest-first order alone would
    // stop it first; at its rank the idle one goes before it.
    let stopped = |index: usize| *agents[index].1.stop.borrow();
    for (index, turn) in [
        (2, AgentState::Idle),
        (0, AgentState::Working),
        (1, AgentState::Idle),
    ] {
        assert!(
            manager
                .agents
                .stop_for_overload(
                    &*manager,
                    crate::daemon::overload::Pressure::Memory(
                        shoal_protocol::test_support::pressure::IN_USE
                    )
                )
                .await
        );
        assert!(stopped(index), "agent {index} stops next");
        let (workspace, execution) = &agents[index];
        let _ = workspace;
        let record = manager.agents.saved_record(&execution.plan.id).await;
        assert_eq!(record.unwrap().turn, Some(turn));
    }
}

#[tokio::test]
async fn overload_stops_the_idle_agent_the_user_interacted_with_longest_ago_first() {
    use crate::{state::AgentState, time::UnixTime};
    let (_root, manager) = manager().await;
    let repo = repository(_root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut executions = Vec::new();
    let interactions = [
        ("recent", Some(2000)),
        ("earlier", Some(1000)),
        ("working", None),
    ];
    for (name, interacted) in interactions {
        let workspace = manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
        let execution = manager
            .agents
            .begin_execution(
                &*manager,
                workspace.id.as_str(),
                None,
                ExecutionKind::Command,
                Caller::root(),
            )
            .await
            .unwrap();
        let id = execution.plan.id.clone();
        manager
            .agents
            .track_agent(
                &*manager,
                &id,
                &shoal_protocol::executions::TrackedAgent::named(name),
                &workspace.id,
                &workspace.name,
                false,
                Duration::ZERO,
            )
            .await;
        let state = match name {
            "working" => AgentState::Working,
            _ => AgentState::Idle,
        };
        manager
            .agents
            .set_agent_state(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                state,
                Some(id.clone()),
                None,
            )
            .await
            .unwrap();
        if let Some(at) = interacted {
            let at = UnixTime::from_seconds(at);
            manager
                .agents
                .record_interaction(&workspace.id, at)
                .await
                .unwrap();
        }
        executions.push(execution);
    }
    // Idle agents stop before the working one, which the user never
    // interacted with, and of them the one interacted with longest ago.
    for index in [1, 0, 2] {
        assert!(
            manager
                .agents
                .stop_for_overload(
                    &*manager,
                    crate::daemon::overload::Pressure::Memory(
                        shoal_protocol::test_support::pressure::IN_USE
                    )
                )
                .await
        );
        assert!(*executions[index].stop.borrow(), "agent {index} stops next");
    }
}

#[tokio::test]
async fn a_turn_reported_after_protection_read_the_turns_counts_as_working() {
    use crate::state::AgentState;
    let (_root, manager) = manager().await;
    let repo = repository(_root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    let execution = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let id = execution.plan.id.clone();
    manager
        .agents
        .track_agent(
            &*manager,
            &id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            false,
            Duration::ZERO,
        )
        .await;
    let selected = SpaceSelector::id(&workspace.id);
    let report = |state| {
        manager
            .agents
            .set_agent_state(&*manager, &selected, state, Some(id.clone()), None)
    };
    report(AgentState::Idle).await.unwrap();
    let turns = manager.agents.agent_turns().await.unwrap();
    assert!(turns[&id].idle());
    // The agent starts a turn while protection scans its processes.
    report(AgentState::Working).await.unwrap();
    let stopped = manager
        .agents
        .stop_agents_by_turn(
            &*manager,
            &Protection::load(crate::daemon::overload::Pressure::Memory(
                shoal_protocol::test_support::pressure::IN_USE,
            )),
            Select::One,
            turns,
        )
        .await;
    assert_eq!(stopped.len(), 1);
    assert_eq!(
        manager.agents.saved_record(&id).await.unwrap().turn,
        Some(AgentState::Working)
    );
}

#[tokio::test]
async fn an_agent_records_its_mode_with_its_execution_workspace_and_last_session() {
    let (root, manager) = manager().await;
    let repo = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "planned".into(), None, None, None)
        .await
        .unwrap();
    assert_eq!(workspace.mode, None);
    let id = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap()
        .plan
        .id;
    let agent = TrackedAgent {
        mode: "plan".into(),
        ..TrackedAgent::named("claude")
    };
    manager
        .agents
        .track_agent(
            &*manager,
            &id,
            &agent,
            &workspace.id,
            &workspace.name,
            true,
            std::time::Duration::ZERO,
        )
        .await;
    let recorded = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(
        recorded.mode.as_ref().map(|mode| mode.as_str()),
        Some("plan")
    );
    let executions = manager
        .spaces
        .workspace_executions(&workspace.id)
        .await
        .unwrap();
    assert_eq!(
        executions[0].mode.as_ref().map(|mode| mode.as_str()),
        Some("plan")
    );
    // The session a restore continues keeps the mode.
    let tracked = manager
        .agents
        .executions()
        .with_agent(&id, |agent| agent.tracked())
        .await
        .unwrap();
    (manager
        .agents
        .seed_exited(&*manager, &workspace.id, &id, &tracked))
    .await
    .unwrap();
    let saved = manager.agents.saved_last_session(&id).await.unwrap();
    assert_eq!(saved.mode, "plan");
    // One saved before modes started in the default mode.
    let earlier: crate::execution::recovery::LastSession = serde_json::from_value(
        serde_json::json!({"execution": "e", "agent": "claude", "mode": "worker"}),
    )
    .unwrap();
    assert_eq!(earlier.mode, "worker");
}

mod forks;
mod idle_stop;
mod interrupts;
mod restart;
