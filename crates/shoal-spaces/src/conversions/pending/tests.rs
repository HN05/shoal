use super::super::decide::Effect;
use super::super::steps::ToWorkspaceState;
use super::*;
use crate::stand_in::Fixture;
use serde_json::json;
use shoal_store::Write;
use shoal_store::kinds::Kind as _;
use shoal_store::watches::Changes;

fn every_permission() -> serde_json::Value {
    json!({
        "issue_open": "propose", "pr_open": "gate", "issue_other_repositories": "deny",
        "merge": "direct", "push": "deny", "api_writes": "deny", "daemon": "propose",
        "admin": "direct", "skip_queue": "deny", "notifications": "deny",
        "decide": "direct", "ci_approve": "direct", "pr_review": "propose", "triggers": "deny", "skills": "propose", "labels": "direct",
        "read_any_space": "deny", "control_any_space": "propose", "agent_tool_calls": "gate",
        "read_store": "propose",
    })
}

fn other_permissions() -> [serde_json::Value; 3] {
    [
        json!({"issue_open": "gate", "issue_other_repositories": "propose", "push": "propose",
            "notifications": "direct", "api_writes": "propose", "agent_tool_calls": "propose"}),
        json!({"issue_open": "direct", "issue_other_repositories": "gate", "push": "gate",
            "api_writes": "direct", "agent_tool_calls": "direct"}),
        json!({"issue_other_repositories": "direct", "push": "direct", "pr_open": "deny",
            "agent_tool_calls": "deny"}),
    ]
}

pub(crate) fn samples() -> Vec<Pending> {
    let [some, more, rest] = other_permissions();
    let completion = |cause: &str| {
        json!({"record": {"head": "a".repeat(40), "cleanup": true, "integrated": false},
            "cause": cause})
    };
    let mut samples = vec![
        json!({
            "mode": "worker",
            "chat": {"scope_token": "token", "id": "c",
                "root_dir": "/home/user", "mode": "chat", "narrowing": every_permission(),
                "space_completion": {"record": {"head": "a".repeat(40), "cleanup": true,
                    "integrated": true, "results": [{"id": 3, "name": "report.md"}],
                    "summary": "found it"}, "error": "cleanup failed", "cause": "manual"}},
            "execution": "e1", "preparation": "op-0", "hook_failure": "the hook failed",
            "restart": {"execution": "e1", "origin": {"host": "tmux", "place": "%1"}},
        }),
        json!({"mode": "worker", "chat": {"id": "c", "mode": "chat"}, "execution": "e2"}),
        json!({"mode": "worker", "chat": {"id": "c", "mode": "chat"}, "execution": "e7",
            "held": true}),
        json!({
            "chat": {"agent": "claude", "execution": "e3",
                "origin": {"host": "rex", "place": "block:1", "group": "session:01a1",
                    "data": {"bin_dir": "/usr/bin"}, "owned": true, "instance": "2",
                    "nested": {"host": "zmx", "place": "chat-1", "nested": {"host": "herdr"}}},
                "mode": "chat", "narrowing": more},
            "held": true,
            "leaving": {"agent": "claude", "session": "s1", "execution": "e3",
                "origin": {"host": "tmux", "place": "%1"}},
        }),
        json!({"chat": {"agent": "claude", "execution": "e4", "origin": null, "mode": "chat",
            "narrowing": {}},
            "leaving": {"agent": "codex", "execution": "e4"}}),
        json!({"execution": "e5", "taking": {"agent": "codex", "mode": "worker",
            "model": {"model": "gpt", "effort": "low"}, "narrowing": some,
            "note": "Carry on"}, "held": true}),
        json!({"execution": "e6", "taking": {"agent": "codex", "mode": "worker",
            "model": {}, "narrowing": {"merge": "propose"}}}),
        json!({"execution": "e6", "taking": {"agent": "codex", "mode": "worker",
            "model": {}, "narrowing": rest}, "restart": {"execution": "e9"}}),
    ];
    let hosts = ["tmux", "terminal", "zellij"];
    samples.extend(hosts.iter().map(|host| {
        json!({"chat": {"agent": "claude", "execution": "e7", "origin": {"host": host},
            "mode": "chat", "narrowing": {}}})
    }));
    let causes = [
        "idle",
        "issue",
        "pr",
        "completion",
        "missing_directory",
        "disk_space",
        "requested",
        "merged",
        "removed",
        "parent",
        "repository",
        "parent_completion",
        "start_failed",
        "blocker",
        "absorbed",
    ];
    samples.extend(causes.iter().map(|cause| {
        json!({"mode": "worker", "chat": {"id": "c", "mode": "chat",
            "space_completion": completion(cause)}, "execution": "e8"})
    }));
    serde_json::from_value(serde_json::Value::Array(samples)).unwrap()
}

pub(crate) fn to_workspace() -> ToWorkspace {
    ToWorkspace {
        mode: crate::model::chat_mode(),
        chat: serde_json::from_value(json!({"scope_token": "token", "id": "w", "mode": "chat"}))
            .unwrap(),
        execution: ExecutionId::generate(),
        preparation: Some("operation".into()),
        hook_failure: None,
        held: false,
        restart: None,
    }
}

pub(crate) fn to_chat() -> ToChat {
    ToChat {
        chat: Box::new(ConvertedChat {
            agent: "claude".into(),
            execution: ExecutionId::generate(),
            origin: None,
            mode: crate::model::chat_mode(),
            narrowing: Default::default(),
        }),
        held: false,
        leaving: None,
    }
}

pub(crate) fn to_agent() -> ToAgent {
    ToAgent {
        execution: ExecutionId::generate(),
        taking: Box::new(Taking {
            agent: "codex".into(),
            mode: crate::model::chat_mode(),
            model: Default::default(),
            narrowing: Default::default(),
            narrowed_from: None,
            note: Some("carry on".into()),
            continues: None,
        }),
        held: false,
        restart: None,
    }
}

pub(crate) fn to_directory() -> ToDirectory {
    ToDirectory::new(
        ExecutionId::generate(),
        Some(WorktreeId::from("w12".to_owned())),
    )
}

async fn stored_in(
    store: &shoal_store::Store,
    id: &str,
    pending: Pending,
    edit: impl FnOnce(&Write<'_>, &SpaceId) -> Result<()> + Send + 'static,
) -> Conversion {
    let id = SpaceId::from(id);
    store
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &id)?;
            record(tx, &id, &pending)?;
            edit(tx, &id)?;
            Ok(conversion(&tx.state(), &id)?.unwrap())
        })
        .await
        .unwrap()
}

async fn stored(
    pending: Pending,
    edit: impl FnOnce(&Write<'_>, &SpaceId) -> Result<()> + Send + 'static,
) -> Conversion {
    let manager = Fixture::new().await;
    stored_in(&manager.store, "w", pending, edit).await
}

fn json(pending: &Pending) -> serde_json::Value {
    serde_json::to_value(pending).unwrap()
}

#[tokio::test]
async fn each_conversion_round_trips_through_its_operation_in_its_first_step() {
    let manager = Fixture::new().await;
    for (id, pending) in [
        ("w", Pending::Workspace(to_workspace())),
        ("c", Pending::Chat(to_chat())),
        ("a", Pending::Agent(to_agent())),
        ("d", Pending::Directory(to_directory())),
        (
            "r",
            Pending::Directory(ToDirectory {
                worktree: None,
                ..to_directory()
            }),
        ),
        (
            "m",
            Pending::Directory(ToDirectory {
                mode: Some(crate::config::modes::ModeName::from("review")),
                releasing: Some(WorktreeId::from("w3".to_owned())),
                ..to_directory()
            }),
        ),
    ] {
        let expected = json(&pending);
        let first = Step::first(&pending);
        let read = stored_in(&manager.store, id, pending, |_, _| Ok(())).await;
        assert_eq!(json(&read.pending), expected);
        assert_eq!(read.step, first);
        assert!(!read.claimed);
    }
}

#[tokio::test]
async fn only_a_conversion_into_a_workspace_wakes_its_spaces_watch() {
    let manager = Fixture::new().await;
    let mut watch = manager.store.watch_records([converting_interest()]);
    stored_in(&manager.store, "c", Pending::Chat(to_chat()), |_, _| Ok(())).await;
    assert_eq!(watch.drain(), None);
    let pending = Pending::Workspace(to_workspace());
    stored_in(&manager.store, "w", pending, |_, _| Ok(())).await;
    let space = (SpaceKind::NAME, Key::new("w"));
    assert_eq!(watch.drain(), Some(Changes::Keys([space].into())));
}

#[tokio::test]
async fn a_space_converts_once_at_a_time() {
    let manager = Fixture::new().await;
    stored_in(&manager.store, "w", Pending::Chat(to_chat()), |_, _| Ok(())).await;
    let again = (manager.store)
        .write(|tx| record(tx, &SpaceId::from("w"), &Pending::Agent(to_agent())))
        .await;
    let error = again.unwrap_err();
    assert!(
        format!("{error:#}").contains("converting already"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_preparation_s_end_moves_the_conversion_on_with_its_hook_failure() {
    let read = stored(Pending::Workspace(to_workspace()), |tx, id| {
        record_prepared(tx, id, "operation", Some("hook exited 1"))
    })
    .await;
    assert_eq!(read.step, Step::ToWorkspace(ToWorkspaceState::Prepared));
    let Pending::Workspace(to) = read.pending else {
        panic!("expected the workspace's conversion: {:?}", read.pending);
    };
    assert_eq!(to.hook_failure.as_deref(), Some("hook exited 1"));
    assert_eq!(to.preparation.as_deref(), Some("operation"));
}

#[tokio::test]
async fn a_cancel_of_a_waiting_switch_forgets_it() {
    let manager = Fixture::new().await;
    let space = SpaceId::from("a");
    stored_in(&manager.store, "a", Pending::Agent(to_agent()), |_, _| {
        Ok(())
    })
    .await;
    let left = (manager.store)
        .write(move |tx| {
            change(tx, &space, &Event::Cancel)?;
            conversion(&tx.state(), &space)
        })
        .await
        .unwrap();
    assert!(left.is_none(), "{left:?}");
}

#[tokio::test]
async fn a_hold_keeps_the_agent_that_carries_on_stopped() {
    let read = stored(Pending::Agent(to_agent()), hold).await;
    assert!(!read.pending.restarts_agent());
}

#[tokio::test]
async fn a_hold_keeps_the_agent_a_workspace_takes_over_stopped() {
    let read = stored(Pending::Workspace(to_workspace()), hold).await;
    assert!(!read.pending.restarts_agent());
}

#[tokio::test]
async fn a_step_begun_under_a_claim_records_it_and_its_state() {
    let manager = Fixture::new().await;
    stored_in(&manager.store, "c", Pending::Chat(to_chat()), |_, _| Ok(())).await;
    let wanted = shoal_daemon_base::claims::Wanted::exclusive(
        shoal_daemon_base::claims::ClaimKind::OperationStep,
        ["c"],
    );
    let space = SpaceId::from("c");
    let begun = manager
        .spaces
        .claims
        .try_take_recorded(wanted, move |tx, claim| {
            begin_step(tx, &space, (&Event::Proceed, Effect::HandOver), claim)
        })
        .await
        .unwrap();
    let (claim, begun) = begun.expect("a begun step");
    assert_eq!(
        begun.step,
        Step::ToChat(super::super::steps::HandoffState::HandingOff)
    );
    let read = (manager.store)
        .read(|db| conversion(db.state(), &SpaceId::from("c")))
        .await
        .unwrap()
        .unwrap();
    assert!(read.claimed);
    claim.release().await.unwrap();
    let read = (manager.store)
        .read(|db| conversion(db.state(), &SpaceId::from("c")))
        .await
        .unwrap()
        .unwrap();
    assert!(!read.claimed);
}

#[tokio::test]
async fn a_step_other_than_the_one_found_due_is_not_begun() {
    let manager = Fixture::new().await;
    let space = SpaceId::from("w");
    stored_in(
        &manager.store,
        "w",
        Pending::Workspace(to_workspace()),
        |tx, id| change(tx, id, &Event::WorktreeFailed).map(drop),
    )
    .await;
    let wanted = shoal_daemon_base::claims::Wanted::exclusive(
        shoal_daemon_base::claims::ClaimKind::OperationStep,
        ["w"],
    );

    let begun = manager
        .spaces
        .claims
        .try_take_recorded(wanted, move |tx, claim| {
            begin_step(tx, &space, (&Event::Proceed, Effect::HandOver), claim)
        })
        .await
        .unwrap();

    assert!(begun.is_none(), "{begun:?}");
    let read = (manager.store)
        .read(|db| conversion(db.state(), &SpaceId::from("w")))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read.step, Step::ToWorkspace(ToWorkspaceState::Undoing));
    assert!(!read.claimed);
}

#[tokio::test]
async fn a_recorded_preparation_wakes_the_relocation() {
    let manager = Fixture::new().await;
    let pending = Pending::Workspace(ToWorkspace {
        preparation: None,
        ..to_workspace()
    });
    let id = SpaceId::from("w");
    let follow_ups = (manager.store)
        .write(move |tx| {
            shoal_store::test_support::seeds::bare_space(tx, &id)?;
            record(tx, &id, &pending)?;
            record_preparation(tx, &id, "operation")
        })
        .await
        .unwrap();
    assert_eq!(follow_ups, FollowUps::wake(Wake::Agents));
}

#[tokio::test]
async fn a_switch_of_a_running_agent_wakes_the_relocation() {
    let manager = Fixture::new().await;
    let id = SpaceId::from("a");
    let (_, follow_ups) = (manager.store)
        .write(move |tx| {
            use shoal_store::test_support::seeds;
            seeds::bare_space(tx, &id)?;
            let running = crate::state::ExecutionState::Running;
            seeds::bare_execution(tx, "running", &id, running)?;
            record_agent_switch(tx, &id, "running".into(), *to_agent().taking)
        })
        .await
        .unwrap();
    assert_eq!(follow_ups, FollowUps::wake(Wake::Agents));
}

#[tokio::test]
async fn a_directory_change_waits_for_a_running_agent_s_turn_and_refuses_a_stopped_one() {
    let manager = Fixture::new().await;
    let id = SpaceId::from("d");
    let recorded = (manager.store)
        .write(move |tx| {
            use shoal_store::test_support::seeds;
            seeds::bare_space(tx, &id)?;
            let stopped = crate::state::ExecutionState::Finished;
            seeds::bare_execution(tx, "stopped", &id, stopped)?;
            let refused =
                record_directory_change(tx, &id, ToDirectory::new("stopped".into(), None));
            let running = crate::state::ExecutionState::Running;
            seeds::bare_execution(tx, "running", &id, running)?;
            let recorded =
                record_directory_change(tx, &id, ToDirectory::new("running".into(), None))?;
            Ok((refused.map_err(|error| error.to_string()), recorded))
        })
        .await
        .unwrap();
    let (refused, follow_ups) = recorded;
    let refusal = refused.unwrap_err();
    assert!(refusal.contains("run the command again"), "{refusal}");
    assert_eq!(follow_ups, FollowUps::wake(Wake::Agents));
}

fn restart() -> Restart {
    Restart {
        execution: ExecutionId::generate(),
        origin: None,
    }
}

#[tokio::test]
async fn a_hand_over_records_the_agent_s_restart_until_its_end_forgets_it() {
    let manager = Fixture::new().await;
    let restart = restart();
    let recorded = restart.clone();
    let read = stored_in(
        &manager.store,
        "w",
        Pending::Workspace(to_workspace()),
        move |tx, id| {
            change(tx, id, &Event::Proceed)?;
            handed_over(tx, id, Some(&recorded))
        },
    )
    .await;
    assert_eq!(read.step, Step::ToWorkspace(ToWorkspaceState::Restarting));
    let Pending::Workspace(to) = read.pending else {
        panic!("expected the workspace's conversion: {:?}", read.pending);
    };
    assert_eq!(to.restart, Some(Box::new(restart)));
    let left = (manager.store)
        .write(|tx| {
            let id = SpaceId::from("w");
            forget(tx, &id)?;
            conversion(&tx.state(), &id)
        })
        .await
        .unwrap();
    assert!(left.is_none(), "{left:?}");
}

#[tokio::test]
async fn a_stopped_switch_records_the_new_tool_s_restart_from_where_it_waits() {
    let restart = restart();
    let recorded = restart.clone();
    let read = stored(Pending::Agent(to_agent()), move |tx, id| {
        handed_over(tx, id, Some(&recorded))
    })
    .await;
    assert_eq!(
        read.step,
        Step::ToAgent(super::super::steps::HandoffState::Restarting)
    );
    let Pending::Agent(to) = read.pending else {
        panic!("expected the switch: {:?}", read.pending);
    };
    assert_eq!(to.restart, Some(Box::new(restart)));
}

#[tokio::test]
async fn a_hand_off_into_a_chat_keeps_the_leaving_agent_for_its_restart() {
    let leaving = crate::spaces::sessions::Leaving {
        agent: "claude".into(),
        session: Some("session-1".into()),
        execution: ExecutionId::generate(),
        origin: None,
        model: Default::default(),
        untold: None,
        restart: None,
    };
    let recorded = leaving.clone();
    let to = to_chat();
    let execution = to.chat.execution.clone();
    let read = stored(Pending::Chat(to), move |tx, id| {
        change(tx, id, &Event::Proceed)?;
        record_leaving(tx, id, Some(&recorded))?;
        record_chat_restart(tx, id, &execution)
    })
    .await;
    assert_eq!(
        read.step,
        Step::ToChat(super::super::steps::HandoffState::Restarting)
    );
    let Pending::Chat(to) = read.pending else {
        panic!("expected the chat's conversion: {:?}", read.pending);
    };
    assert_eq!(to.leaving, Some(Box::new(leaving)));
}

#[tokio::test]
async fn a_restart_goes_on_only_for_its_conversion_and_agent_until_a_stop_holds_it() {
    let manager = Fixture::new().await;
    let restart = restart();
    let recorded = restart.clone();
    let conversion = stored_in(
        &manager.store,
        "w",
        Pending::Agent(to_agent()),
        move |tx, id| handed_over(tx, id, Some(&recorded)),
    )
    .await;
    let id = SpaceId::from("w");
    let restarting = Restarting {
        conversion: conversion.id,
        execution: restart.execution,
    };
    let stale = Restarting {
        execution: ExecutionId::generate(),
        ..restarting.clone()
    };
    let later = Restarting {
        conversion: OperationId::from(i64::from(conversion.id) + 1),
        ..restarting.clone()
    };
    let state = manager.store.state();
    assert!(restarts(&state, &id, &restarting).unwrap());
    assert!(!restarts(&state, &id, &stale).unwrap());
    assert!(!restarts(&state, &id, &later).unwrap());

    let held = id.clone();
    (manager.store)
        .write(move |tx| hold(tx, &held).map(drop))
        .await
        .unwrap();

    assert!(!restarts(&manager.store.state(), &id, &restarting).unwrap());
}
