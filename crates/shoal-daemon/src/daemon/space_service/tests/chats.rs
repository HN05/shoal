use crate::daemon::Manager;
use crate::daemon::scope::Access;
use crate::daemon::scope::Caller;
use crate::model::Repository;
use crate::model::Space;
use crate::model::Workspace;
use crate::model::WorkspaceRef;
use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};

use crate::model::EventCause;
use crate::paths::StateFiles;
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::state::{QueueKind, QueueState};
use crate::time::UnixTime;
use crate::{
    daemon::{
        events::{EventItem, EventKind},
        test_support::{chat_process, ended, manager, repository},
    },
    model::{RefWorktree, SpaceRef},
};
use shoal_agents::queue::store::seeds;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;

/// Chat creations and renames, and workspace parent changes, in journal
/// order.
async fn chat_events(manager: &Manager) -> Vec<String> {
    manager
        .space_events(None, 100)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|item| match item {
            EventItem::Event(event)
                if event.details.worktree.is_none()
                    && matches!(
                        event.details.kind(),
                        EventKind::Created | EventKind::Renamed
                    ) =>
            {
                Some(format!("{} {}", event.details.kind(), event.details.name))
            }
            EventItem::Event(event) if event.details.kind() == EventKind::ParentChanged => {
                let shoal_protocol::events::SpaceEvent::ParentChanged { parent } =
                    &event.details.event
                else {
                    return None;
                };
                let parent = parent.as_ref().map(|parent| &parent.id);
                Some(format!("{} {parent:?}", event.details.name))
            }
            EventItem::Event(_)
            | EventItem::File(_)
            | EventItem::Shoal(_)
            | EventItem::Gap { .. } => None,
        })
        .collect()
}

/// A registered repository with the ready workspace `worker`.
async fn workspace(root: &std::path::Path, manager: &Manager) -> (Repository, Workspace) {
    let checkout = repository(root, "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    (repo, workspace)
}
#[tokio::test]
async fn chats_stop_with_their_process_and_keep_the_workspaces_they_open() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let ending = manager
        .start_chat(
            repo.id.clone().into(),
            "stopping".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let running = manager
        .start_chat(
            repo.id.clone().into(),
            "running".into(),
            "codex".into(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        (ending.name.as_str(), running.name.as_str()),
        ("stopping", "running")
    );
    assert_eq!(
        manager.spaces.chats().await.unwrap(),
        [ending.clone(), running.clone()]
    );

    manager
        .spaces
        .assign_parent(&*manager, &workspace.id, Some(ending.id.clone()))
        .await
        .unwrap();
    assert_eq!(
        manager
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .unwrap()
            .parent
            .map(|parent| parent.id),
        Some(ending.id.clone())
    );
    // An unknown chat gives the workspace to the user rather than failing.
    manager
        .spaces
        .assign_parent(&*manager, &workspace.id, Some("gone".into()))
        .await
        .unwrap();
    assert_eq!(
        manager
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .unwrap()
            .parent
            .map(|parent| parent.id),
        None
    );
    manager
        .spaces
        .assign_parent(&*manager, &workspace.id, Some(ending.id.clone()))
        .await
        .unwrap();

    // The chat stops with its agent, waiting for `shoal resume` with its
    // workspace and its name; an agent that saved no session leaves it
    // naming none.
    manager.agents.end_executions(&*manager, &ending.id).await;
    let worker = SpaceRef {
        id: workspace.id.clone(),
        name: workspace.name.clone(),
        worktree: Some(RefWorktree {
            branch: workspace.branch().cloned(),
        }),
    };
    let stopped = Space {
        children: vec![worker],
        agent: None,
        space_state: SpaceState::of(&SpaceSnapshot::chat()),
        ..ending.clone()
    };
    assert_eq!(
        manager.spaces.chats().await.unwrap(),
        [stopped.clone(), running.clone()]
    );
    assert_eq!(
        manager
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .unwrap()
            .parent
            .map(|parent| parent.id),
        Some(ending.id.clone())
    );
    assert_eq!(
        chat_events(&manager).await,
        [
            format!("{} stopping", EventKind::Created),
            format!("{} running", EventKind::Created),
            format!("worker {:?}", Some(&ending.id)),
            "worker None".to_owned(),
            format!("worker {:?}", Some(&ending.id)),
        ]
    );
}

#[tokio::test]
async fn a_chat_keeps_the_session_its_agent_reports() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.into(), "reporter".into(), "claude".into(), None)
        .await
        .unwrap();
    let sessions = || async {
        let reported = manager.spaces.reported_sessions(&chat.id).await.unwrap();
        (reported.into_iter())
            .map(|reported| reported.session.to_string())
            .collect::<Vec<_>>()
    };
    assert!(sessions().await.is_empty());
    let execution = manager.spaces.workspace_executions(&chat.id).await.unwrap()[0]
        .id
        .clone();
    let selector = SpaceSelector::id(&chat.id);
    let report = |session: Option<&str>| {
        manager.agents.set_agent_state(
            &*manager,
            &selector,
            crate::state::AgentState::Idle,
            Some(execution.clone()),
            session.map(Into::into),
        )
    };
    report(Some("session-1")).await.unwrap();
    // A report without a session, or with another, keeps the latest one.
    for session in [None, Some("session-2")] {
        report(session).await.unwrap();
    }
    assert_eq!(sessions().await, ["session-2"]);
    report(Some("../escape")).await.unwrap_err();
}

#[tokio::test]
async fn a_chat_shows_its_agents_turn_state_until_it_stops() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    let shown = || async {
        let chats = manager.spaces.chats().await.unwrap();
        chats[0].agent_state.map(|status| status.state)
    };
    assert_eq!(shown().await, None);
    let selected = SpaceSelector::id(&chat.id);
    let agent = manager.spaces.workspace_executions(&chat.id).await.unwrap()[0]
        .id
        .clone();
    let report = |state| {
        manager
            .agents
            .set_agent_state(&*manager, &selected, state, Some(agent.clone()), None)
    };
    report(crate::state::AgentState::Waiting).await.unwrap();
    assert_eq!(shown().await, Some(crate::state::AgentState::Waiting));

    // The state ends with the chat's agent, and a report arriving after
    // the stop is not recorded.
    manager.agents.end_executions(&*manager, &chat.id).await;
    assert!(!manager.spaces.chats().await.unwrap()[0].space_state.runs());
    assert_eq!(shown().await, None);
    report(crate::state::AgentState::Working).await.unwrap();
    assert_eq!(shown().await, None);
}

#[tokio::test]
async fn chats_and_workspaces_may_share_a_name() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let worker = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let start =
        |name: &str| manager.start_chat(repo.id.clone().into(), name.into(), "claude".into(), None);

    // A chat takes a workspace's name or another chat's, unchanged.
    let first = start("worker").await.unwrap();
    let second = start("worker").await.unwrap();
    assert_eq!(
        (first.name.as_str(), second.name.as_str()),
        ("worker", "worker")
    );
    assert_ne!(first.id, second.id);

    // A workspace on another branch keeps the name its branch gives, and a
    // branch rename leaves the name as it was.
    let talk = manager
        .create_workspace(&repo.id, "talk".into(), None, None, None)
        .await
        .unwrap();
    assert_eq!(talk.name, "talk");
    let renamed = manager
        .spaces
        .rename_branch(&*manager, &SpaceSelector::id(&worker.id), "renamed", None)
        .await
        .unwrap();
    assert_eq!(
        (
            renamed.name.as_str(),
            renamed.branch().map(BranchName::as_str)
        ),
        ("worker", Some("renamed"))
    );
}

#[tokio::test]
async fn a_renamed_chat_keeps_its_files() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let start = |name: &str| {
        manager.start_chat(
            repo.id.clone().into(),
            name.into(),
            "happy-claude".into(),
            None,
        )
    };
    let talk = start("talk").await.unwrap();
    start("other").await.unwrap();

    let rename = async |chat: &str, name: &str| {
        let renamed = (manager
            .spaces
            .rename_space(&SpaceSelector::Id(chat.into()), &name.into()))
        .await?;
        let chat = renamed.space;
        assert!(chat.worktree().is_none(), "renamed a workspace");
        anyhow::Ok((chat, renamed.previous_name))
    };
    assert!(rename("gone", "topic").await.is_err());
    assert_eq!(
        rename(talk.id.as_str(), "talk").await.unwrap(),
        (talk.clone(), "talk".into())
    );

    // The reply names the chat as it was before.
    let (renamed, previous_name) = rename(talk.id.as_str(), "topic").await.unwrap();
    assert_eq!(
        renamed,
        Space {
            name: "topic".into(),
            ..talk.clone()
        }
    );
    assert_eq!(previous_name, "talk");
    let chats = manager.spaces.chats().await.unwrap();
    assert!(chats.contains(&renamed), "{chats:?}");

    // The old name is free, and the rename is journaled.
    start("talk").await.unwrap();
    assert_eq!(
        chat_events(&manager).await,
        [
            format!("{} talk", EventKind::Created),
            format!("{} other", EventKind::Created),
            format!("{} topic", EventKind::Renamed),
            format!("{} talk", EventKind::Created),
        ]
    );
}

#[tokio::test]
async fn a_chat_execution_recreates_a_missing_tmpdir() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    let tmp_dir = chat.tmp_dir.clone().unwrap();
    manager.agents.end_executions(&*manager, &chat.id).await;
    std::fs::remove_dir(&tmp_dir).unwrap();
    manager.run_chat_agent(chat, None).await.unwrap();
    assert!(tmp_dir.is_dir(), "its agent's first command needs it");
}

#[tokio::test]
async fn a_chat_has_its_own_tmpdir_until_it_is_removed() {
    use std::os::unix::fs::PermissionsExt;
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    let tmp_dir = chat.tmp_dir.clone().unwrap();
    let directory = repo.workspaces_dir.clone();
    assert_eq!(tmp_dir, directory.join(".tmp").join(&chat.id));
    let mode = std::fs::metadata(&tmp_dir).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(
        manager
            .spaces
            .space_environment(&*manager, &SpaceSelector::id(&chat.id))
            .await
            .unwrap()[crate::env::TMPDIR],
        tmp_dir.to_str().unwrap()
    );
    std::fs::write(tmp_dir.join("scratch"), "garbage").unwrap();

    // A stopped chat keeps it.
    manager.agents.end_executions(&*manager, &chat.id).await;
    assert!(!manager.spaces.chats().await.unwrap()[0].space_state.runs());
    assert!(tmp_dir.exists());
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&chat.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(manager.spaces.chats().await.unwrap().is_empty());
    assert!(!tmp_dir.exists());
    // Its log records the removal with its cause, as a workspace's does.
    let entries = (manager.space_log(
        &SpaceSelector::id(&chat.id),
        shoal_protocol::log::LogFilter::Entries,
        50,
    ))
    .await
    .unwrap();
    let removed = entries.into_iter().rev().find_map(|entry| match entry {
        shoal_protocol::log::LogEntry::Event(event) => Some(event.details),
        _ => None,
    });
    let removed = removed.map(|details| (details.kind(), details.cause));
    assert_eq!(
        removed,
        Some((EventKind::Removed, Some(EventCause::Manual)))
    );

    // A chat that cannot have one is forgotten at once.
    std::fs::remove_dir_all(directory.join(".tmp")).unwrap();
    std::fs::create_dir(directory.join(".tmp")).unwrap();
    manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap_err();
    assert!(manager.spaces.chats().await.unwrap().is_empty());
    // The journal ends the start it recorded.
    let ended = (manager.store)
        .read(|db| {
            let entries = shoal_store::test_support::journal::entries(db)?;
            let created = (entries.iter().rev()).find(|entry| entry.kind == "created");
            let space = created.and_then(|created| created.space.clone());
            let mut of_space = entries.iter().filter(|entry| entry.space == space);
            Ok(of_space.next_back().map(|entry| entry.kind.clone()))
        })
        .await
        .unwrap();
    assert_eq!(ended, Some(EventKind::Removed.to_string()));
}

#[tokio::test]
async fn a_removed_chat_takes_its_executions_restores_and_recovery_records() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    // Its agent runs while a stopped one waits for its restore.
    let (id, repository) = (chat.id.clone(), repo.id.clone());
    manager
        .store
        .write(move |db| {
            let entry = seeds::QueueEntry {
                repository: Some(repository),
                space: Some(id),
                execution: Some("stopped".into()),
                name: "talk".into(),
                created_at: UnixTime::from_seconds(1),
                ..seeds::QueueEntry::new("restore", QueueKind::Restore, QueueState::Queued)
            };
            seeds::queue_entry(db, &entry)
        })
        .await
        .unwrap();
    let state = manager.paths.space_state(&chat.id);
    (manager.agents.seed_saved_json(
        &chat.id,
        &"stopped".into(),
        r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#,
    ))
    .await
    .unwrap();

    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&chat.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let left = manager
        .store
        .write(|db| {
            let executions = shoal_store::all_executions(db)?.len();
            Ok(executions + seeds::entry_count(db)?)
        })
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert!(!state.exists());
    assert!(
        manager
            .agents
            .saved_record(&"stopped".into())
            .await
            .is_none()
    );
}

#[tokio::test]
async fn removing_a_chat_removes_the_workspaces_below_it_first_and_stops_its_agent() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    let opened = manager
        .spaces
        .create_workspace_below(
            &*manager,
            repo.id.clone().into(),
            "opened".into(),
            None,
            Default::default(),
            Some(chat.id.clone()),
        )
        .await
        .unwrap();
    let split = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&opened.id),
            "split".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let other = manager
        .create_workspace(&repo.id, "other".into(), None, None, None)
        .await
        .unwrap();

    // A removal the user confirmed for fewer spaces than are below it takes
    // none of them, and the chat stays.
    manager
        .spaces
        .remove_selected(
            &*manager,
            &manager.named("talk").await,
            UnsavedWork::taking(vec![opened.id.clone()]),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap_err();
    assert!(manager.spaces.workspace_by_id(&split.id).await.is_ok());
    assert!(
        manager
            .spaces
            .space(&manager.named("talk").await)
            .await
            .is_ok()
    );

    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &manager.named("talk").await,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(removed.children, ["split", "opened"]);
    assert!(manager.spaces.workspace_by_id(&opened.id).await.is_err());
    assert!(manager.spaces.workspace_by_id(&split.id).await.is_err());
    assert!(manager.spaces.workspace_by_id(&other.id).await.is_ok());
    assert!(manager.spaces.chats().await.unwrap().is_empty());
    // The removal took the chat's agent.
    assert!(manager.agents.running_agents().await.unwrap().is_empty());
}

/// Removing a chat stops a process carrying its identity outside its
/// executions, which would otherwise work on in what the removal deletes.
#[tokio::test]
async fn removing_a_chat_stops_its_processes_outside_its_executions() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    let process = chat_process(&manager, &chat).await;

    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&chat.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();

    assert!(ended(process));
}

#[tokio::test]
async fn a_workspace_whose_creation_fails_stays_below_the_chat_that_opened_it() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    // A base that does not resolve fails the worktree after the record.
    manager
        .spaces
        .create_workspace_below(
            &*manager,
            repo.id.clone().into(),
            "broken".into(),
            Some("does-not-exist".into()),
            Default::default(),
            Some(chat.id.clone()),
        )
        .await
        .unwrap_err();
    // It is the chat's to inspect and remove, and goes with the chat.
    let broken = manager
        .spaces
        .workspace(&manager.named("broken").await)
        .await
        .unwrap();
    assert_eq!(broken.state, crate::state::WorkspaceState::Failed);
    assert_eq!(broken.parent.map(|parent| parent.id), Some(chat.id));
}

#[tokio::test]
async fn a_chat_being_removed_takes_no_new_space() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    // A creation that reaches its record after the removal began is refused,
    // rather than leaving a space below the chat that the removal missed.
    let _removal = manager.spaces.space_removals.reserve(&chat.id).unwrap();
    manager
        .spaces
        .create_workspace_below(
            &*manager,
            repo.id.clone().into(),
            "late".into(),
            None,
            Default::default(),
            Some(chat.id.clone()),
        )
        .await
        .unwrap_err();
    manager
        .spaces
        .create_commit_workspace(
            &*manager,
            repo.id.clone().into(),
            (Some(chat.id.clone()), Caller::root()),
            crate::protocol::CommitStart::Revision(None),
            Default::default(),
        )
        .await
        .unwrap_err();
    let start = crate::daemon::chats::NewChat {
        pooled: None,
        disposable: false,
        priority: None,
        narrowing: Default::default(),
        mode: "chat".into(),
        name: "late-chat".into(),
        agent: "claude".into(),
        origin: None,
        parent: Some(chat.id.clone()),
    };
    manager
        .spaces
        .start_new_chat(&*manager, Some(repo.id.clone().into()), None, start)
        .await
        .unwrap_err();
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
    let chats = manager.spaces.chats().await.unwrap();
    assert_eq!(chats.len(), 1, "{chats:?}");
}

#[tokio::test]
async fn a_chat_reads_the_workspace_it_runs_in_but_does_not_change_it() {
    use crate::{
        daemon::scope::{Caller, authorize},
        forge::items::link::Selection,
        protocol::{DiffMethod, ItemContext, ItemMethod, Operation, SpaceMethod, WorkspaceMethod},
    };
    let (temp, manager) = manager().await;
    let (repo, workspace) = workspace(temp.path(), &manager).await;
    let other = manager
        .create_workspace(&repo.id, "other".into(), None, None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat_in_workspace(
            &SpaceSelector::id(&workspace.id),
            "worker-chat".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let caller = Caller {
        space_id: chat.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
    };
    manager
        .agents
        .executions()
        .issue_scope("chat".into(), caller.clone())
        .await;
    let listed = manager
        .coordination
        .visible_spaces(&*manager, &caller)
        .await
        .unwrap();
    let names: Vec<_> = listed.into_iter().map(|listed| listed.name).collect();
    assert_eq!(names, ["worker-chat", "worker"]);

    let status = |space: &str| {
        Operation::from(SpaceMethod::SpaceStatus {
            space: space.into(),
        })
    };
    let diff = Operation::from(DiffMethod::DiffBase {
        workspace: SpaceSelector::id(&workspace.id),
    });
    let items = Operation::from(ItemMethod::SelectItems {
        target: ItemContext::space(SpaceSelector::id(&workspace.id)).into(),
        selection: Selection::default(),
        elsewhere: false,
    });
    for mut read in [status(workspace.id.as_str()), diff, items] {
        authorize(&manager, Some(&"chat".into()), &mut read)
            .await
            .unwrap();
    }
    let mut change = Operation::from(WorkspaceMethod::SetBaseWorkspace {
        workspace: SpaceSelector::id(&workspace.id),
        base: None,
    });
    let refused = authorize(&manager, Some(&"chat".into()), &mut change).await;
    assert!(refused.is_err());
    let refused = authorize(
        &manager,
        Some(&"chat".into()),
        &mut status(other.id.as_str()),
    )
    .await;
    assert!(refused.is_err());
}

#[tokio::test]
async fn a_chat_in_a_workspace_names_it_and_runs_only_while_its_worktree_is_there() {
    let (temp, manager) = manager().await;
    let (repo, workspace) = workspace(temp.path(), &manager).await;
    let chat = manager
        .start_chat_in_workspace(
            &SpaceSelector::id(&workspace.id),
            "worker-chat".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let named = Some(WorkspaceRef {
        id: workspace.id.clone(),
        name: workspace.name.clone(),
        branch: workspace.branch().cloned(),
    });
    assert_eq!(
        (chat.repository_id(), chat.workdir.workspace()),
        (Some(&repo.id), named.as_ref())
    );
    // The chat is no child of the workspace, whose agent it is not.
    let recorded = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert!(recorded.children.is_empty());

    // A stopped chat keeps naming the workspace.
    manager.agents.end_executions(&*manager, &chat.id).await;
    let stopped = manager.spaces.chats().await.unwrap();
    assert!(!stopped[0].space_state.runs());
    assert_eq!(stopped[0].workdir.workspace().cloned(), named);

    let moved = temp.path().join("moved");
    std::fs::rename(&workspace.path, &moved).unwrap();
    let restore = || {
        manager
            .agents
            .begin_agent_execution(&*manager, chat.id.as_str())
    };
    assert!(restore().await.is_err());
    std::fs::rename(&moved, &workspace.path).unwrap();
    restore().await.unwrap();
    let restored = manager.spaces.find_space(&chat.id).await.unwrap().unwrap();
    assert!(restored.worktree().is_none());
    assert_eq!(
        (
            restored.space_state.runs(),
            restored.workdir.workspace().cloned()
        ),
        (true, named)
    );
}

#[tokio::test]
async fn a_chat_records_the_mode_its_agent_started_in() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let start = crate::daemon::chats::NewChat {
        pooled: None,
        disposable: false,
        priority: None,
        narrowing: Default::default(),
        mode: "plan".into(),
        name: "repo-plan-7".into(),
        agent: "claude".into(),
        origin: None,
        parent: None,
    };
    let chat = manager
        .spaces
        .start_new_chat(&*manager, Some(repo.id.clone().into()), None, start)
        .await
        .unwrap();
    assert_eq!(chat.agent_mode(), "plan");
    let chats = manager.spaces.chats().await.unwrap();
    assert_eq!(chats[0].agent_mode(), "plan");
}

#[tokio::test]
async fn a_chat_s_log_shows_a_removal_that_failed() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    manager
        .spaces
        .create_workspace_below(
            &*manager,
            repo.id.clone().into(),
            "opened".into(),
            None,
            Default::default(),
            Some(chat.id.clone()),
        )
        .await
        .unwrap();
    let selector = SpaceSelector::id(&chat.id);
    // Confirmed without the workspace below it, the removal fails.
    manager
        .spaces
        .remove_selected(
            &*manager,
            &selector,
            UnsavedWork::taking(Vec::new()),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap_err();

    let entries = manager
        .space_log(&selector, shoal_protocol::log::LogFilter::Entries, 50)
        .await
        .unwrap();
    let removal: Vec<_> = (entries.into_iter())
        .filter_map(|entry| match entry {
            shoal_protocol::log::LogEntry::Event(event) => Some(event.details.kind()),
            _ => None,
        })
        .filter(|kind| matches!(kind, EventKind::RemovalStarted | EventKind::Retained))
        .collect();
    assert_eq!(removal, [EventKind::RemovalStarted, EventKind::Retained]);
}

#[tokio::test]
async fn a_chats_removal_waits_for_its_running_hook() {
    use crate::daemon::claims::{ClaimMode, ResourcesBusy};
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&chat.id);
    let hook = (manager.claims)
        .space_resources([&chat.id], ClaimMode::Exclusive)
        .await
        .unwrap();
    let error = manager
        .spaces
        .remove_selected(
            &*manager,
            &selector,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap_err();
    assert!(error.is::<ResourcesBusy>(), "{error:#}");
    assert!(!manager.spaces.space_removals.reserved(&chat.id));
    hook.release().await.unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &selector,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
}
