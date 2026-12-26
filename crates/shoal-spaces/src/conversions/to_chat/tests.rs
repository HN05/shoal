use crate::stand_in::Fixture;
use crate::{
    conversions::pending::ConvertedChat,
    model::{HoldPlacer, Repository},
};
use shoal_core::test_support::{git, repository};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::progress::ProgressChange;
use shoal_protocol::space_names::SpaceSelector;

async fn registered(root: &std::path::Path, manager: &Fixture) -> Repository {
    let path = repository(root, "repo");
    manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap()
}

fn saved_session(execution: &ExecutionId) -> crate::execution::recovery::SavedEntry {
    let carried_on = crate::execution::recovery::LastSession {
        turn: None,
        execution: execution.clone(),
        agent: "claude".into(),
        session: Some("s1".into()),
        moved: false,
        copied: None,
        converted: false,
        handoff: None,
        origin: None,
        stop: None,
        model: Default::default(),
        mode: crate::config::modes::ModeName::DEFAULT,
        narrowing: Default::default(),
    };
    crate::execution::recovery::SavedEntry {
        execution: execution.clone(),
        saved_at: crate::time::UnixTime::from_seconds(1),
        restorer: shoal_protocol::executions::Restorer::User,
        claimed: false,
        value: crate::execution::recovery::SavedValue::LastSession(Box::new(carried_on)),
    }
}

async fn refusal(manager: &Fixture, id: &shoal_ids::space_ids::SpaceId) -> String {
    let refused = manager
        .spaces
        .remove_worked_worktree(&**manager, id)
        .await
        .unwrap_err();
    format!("{refused:#}")
}

#[tokio::test]
async fn a_workspace_the_user_holds_stays_one() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    (manager
        .spaces
        .acquire_hold(&*manager, &selector, "keep".into(), None, HoldPlacer::User))
    .await
    .unwrap();

    let refused = refusal(&manager, &workspace.id).await;

    assert!(refused.contains("the user holds"), "{refused}");
}

#[tokio::test]
async fn a_worktree_a_space_the_user_holds_holds_stays() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let keeper = manager
        .create_workspace(&repo.id, "keeper".into(), None, None, None)
        .await
        .unwrap();
    let (holder, held) = (keeper.id.clone(), workspace.repository.worktree.id.clone());
    (manager.store)
        .write(move |tx| {
            let read = crate::model::Access::Read;
            crate::accesses::records::grant(
                tx,
                &holder,
                &held,
                read,
                Some(crate::model::WorktreeHold::default()),
            );
            Ok(())
        })
        .await
        .unwrap();
    let selector = SpaceSelector::id(&keeper.id);
    (manager
        .spaces
        .acquire_hold(&*manager, &selector, "keep".into(), None, HoldPlacer::User))
    .await
    .unwrap();

    let refused = refusal(&manager, &workspace.id).await;

    assert!(refused.contains("which are the user's"), "{refused}");
    assert!(workspace.path.exists());
}

#[tokio::test]
async fn a_workspace_another_builds_on_stays_one() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let base = manager
        .create_workspace(&repo.id, "base".into(), None, None, None)
        .await
        .unwrap();
    let stacked = manager
        .create_workspace(&repo.id, "stacked".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&stacked.id);
    (manager
        .spaces
        .set_base_workspace(&*manager, &selector, Some(base.id.to_string())))
    .await
    .unwrap();

    let refused = refusal(&manager, &base.id).await;

    assert!(
        refused.contains("builds on the branch of base"),
        "{refused}"
    );
}

#[tokio::test]
async fn the_worktree_of_a_workspace_whose_agent_never_ran_goes_at_once() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();

    let goes = (manager.spaces)
        .remove_worked_worktree(&*manager, &workspace.id)
        .await
        .unwrap();

    assert_eq!(goes, shoal_protocol::removal::WorktreeGoes::Now);
    assert!(!workspace.path.exists());
    let state = manager.store.state();
    assert_eq!(
        shoal_store::spaces::worktree_of(&state, &workspace.id),
        None
    );
    let worktree = &workspace.repository.worktree.id;
    let removed = crate::worktree_removals::records::read(&state, worktree).unwrap();
    assert_eq!(
        removed.worker.map(|worker| worker.space_id).as_ref(),
        Some(&workspace.id)
    );
    assert!(!manager.spaces.converting(&workspace.id).await.unwrap());
}

#[tokio::test]
async fn a_workspace_whose_agent_waits_in_the_queue_keeps_its_worktree() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.agents = Box::new(crate::stand_in::agents::Unsaved { queued: true });
    })
    .await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();

    let refused = refusal(&manager, &workspace.id).await;

    assert!(refused.contains("agent queue"), "{refused}");
    assert!(workspace.path.exists());
    let state = manager.store.state();
    let worktree = &workspace.repository.worktree.id;
    assert!(crate::worktree_removals::records::read(&state, worktree).is_none());
}

#[tokio::test]
async fn restoring_a_recorded_worktree_whose_creation_failed_creates_it_for_its_worker() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let new = crate::workspace::NewWorkspace {
        pending: true,
        ..Default::default()
    };
    let workspace = (manager.spaces)
        .create_workspace_with(&*manager, &repo.id, "worker".into(), None, new)
        .await
        .unwrap();
    assert!(!workspace.path.exists());

    let number = workspace.repository.worktree.number;
    let selector = shoal_protocol::model::WorktreeSelector::Number(number);
    let restored = (manager.spaces)
        .restore_worktree(&*manager, &selector, None)
        .await
        .unwrap();

    assert!(workspace.path.exists());
    let worker = restored.worker.map(|worker| worker.id);
    assert_eq!(worker.as_ref(), Some(&workspace.id));
}

#[tokio::test]
async fn the_worktree_of_a_disposable_workspace_keeps_a_record_for_its_restore() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let new = crate::workspace::NewWorkspace {
        options: crate::protocol::CreationOptions {
            disposable: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let workspace = (manager.spaces)
        .create_workspace_with(&*manager, &repo.id, "scratch".into(), None, new)
        .await
        .unwrap();

    (manager.spaces)
        .remove_worked_worktree(&*manager, &workspace.id)
        .await
        .unwrap();

    let state = manager.store.state();
    let worktree = &workspace.repository.worktree.id;
    assert!(crate::worktree_removals::records::read(&state, worktree).is_some());
}

#[tokio::test]
async fn a_worker_whose_agent_never_ran_works_in_its_restored_worktree_again() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let id = workspace.id.clone();
    let mode = crate::config::modes::ModeName::from("review");
    let recorded = mode.clone();
    (manager.store)
        .write(move |tx| crate::spaces::records::set_mode(tx, &id, Some(recorded)))
        .await
        .unwrap();
    (manager.spaces)
        .remove_worked_worktree(&*manager, &workspace.id)
        .await
        .unwrap();

    let number = workspace.repository.worktree.number;
    let selector = shoal_protocol::model::WorktreeSelector::Number(number);
    (manager.spaces)
        .restore_worktree(&*manager, &selector, None)
        .await
        .unwrap();

    let state = manager.store.state();
    let worktree = &workspace.repository.worktree.id;
    assert_eq!(
        shoal_store::spaces::worktree_of(&state, &workspace.id).as_ref(),
        Some(worktree)
    );
    let space = shoal_store::spaces::space(&state, &workspace.id).unwrap();
    assert_eq!(space.record.mode.as_ref(), Some(&mode));
}

#[tokio::test]
async fn a_worker_whose_agent_saved_its_session_moves_back_into_its_restored_worktree() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let id = workspace.id.clone();
    let mode = crate::config::modes::ModeName::from("review");
    let recorded = mode.clone();
    (manager.store)
        .write(move |tx| crate::spaces::records::set_mode(tx, &id, Some(recorded)))
        .await
        .unwrap();
    let execution = ExecutionId::generate();
    manager.save_entry(&workspace.id, saved_session(&execution));
    let chat = ConvertedChat {
        agent: "claude".into(),
        execution,
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    (manager.spaces)
        .convert_worktree_to_chat(&*manager, &workspace.id, &chat)
        .await
        .unwrap();

    let number = workspace.repository.worktree.number;
    let selector = shoal_protocol::model::WorktreeSelector::Number(number);
    let restored = (manager.spaces)
        .restore_worktree(&*manager, &selector, None)
        .await
        .unwrap();

    let returning = shoal_protocol::model::ReturningWorker {
        number: workspace.number,
        name: workspace.name.clone(),
        after_turn: false,
    };
    assert_eq!(
        restored.returning,
        Some(returning),
        "{:?}",
        restored.warnings
    );
    assert!(restored.worker.is_none());
    let state = manager.store.state();
    let worktree = &workspace.repository.worktree.id;
    assert_eq!(
        shoal_store::spaces::worktree_of(&state, &workspace.id).as_ref(),
        Some(worktree)
    );
    let space = shoal_store::spaces::space(&state, &workspace.id).unwrap();
    assert_eq!(space.record.mode.as_ref(), Some(&mode));
    assert!(!manager.spaces.converting(&workspace.id).await.unwrap());
}

#[tokio::test]
async fn the_worktree_goes_with_a_checkpoint_and_the_space_stays_a_chat() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            "part".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    std::fs::write(workspace.path.join("notes.txt"), "unsaved").unwrap();
    let status = ProgressChange::Status(Some("Merged".into()));
    (manager
        .spaces
        .set_progress(&*manager, &SpaceSelector::id(&workspace.id), status))
    .await
    .unwrap();
    let execution = ExecutionId::generate();
    let saved = saved_session(&execution);
    manager.save_entry(&workspace.id, saved);
    let chat = ConvertedChat {
        agent: "claude".into(),
        execution,
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };

    manager
        .spaces
        .convert_worktree_to_chat(&*manager, &workspace.id, &chat)
        .await
        .unwrap();

    assert!(!workspace.path.exists());
    assert!(manager.closed_places.lock().unwrap().is_empty());
    let checkout = repo.path.clone();
    git(
        &checkout,
        &["rev-parse", "--verify", "refs/heads/fix-login"],
    );
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_err());
    let converted = manager
        .spaces
        .find_space(&workspace.id)
        .await
        .unwrap()
        .unwrap();
    assert!(converted.worktree().is_none());
    assert_eq!(
        (converted.number, &converted.name),
        (workspace.number, &workspace.name)
    );
    assert!(!converted.space_state.runs());
    let status = converted.progress.and_then(|progress| progress.status);
    assert_eq!(status.as_deref(), Some("Merged"));
    let children: Vec<_> = converted.children.iter().map(|child| &child.id).collect();
    assert_eq!(children, [&child.id]);
    let worktree = &workspace.repository.worktree.id;
    let record = crate::worktree_removals::records::read(&manager.store.state(), worktree)
        .expect("a removal record restores the files");
    assert_eq!(
        record.worker.map(|worker| worker.space_id).as_ref(),
        Some(&workspace.id)
    );
    let checkpoint = (manager.spaces)
        .numbered_checkpoint(&workspace, record.checkpoint)
        .await
        .unwrap();
    assert_ne!(checkpoint.commit, checkpoint.head);
    let removed = manager.spaces.removed_workspaces().await.unwrap();
    assert!(removed.is_empty(), "{removed:?}");
}

#[tokio::test]
async fn a_workspace_that_becomes_a_chat_keeps_only_the_chats_own_token() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.coordination.callers = Box::new(crate::stand_in::coordination::callers::Unconnected);
    })
    .await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let exported = (manager
        .spaces
        .issue_scope(&SpaceSelector::id(&workspace.id)))
    .await
    .unwrap();
    let chat = ConvertedChat {
        agent: "claude".into(),
        execution: ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };

    (manager
        .spaces
        .convert_worktree_to_chat(&*manager, &workspace.id, &chat))
    .await
    .unwrap();

    assert!(
        manager
            .coordination
            .caller(&*manager, &exported)
            .await
            .unwrap()
            .is_none()
    );
    let token = manager.spaces.chat_scope(&workspace.id).await.unwrap();
    let caller = manager
        .coordination
        .caller(&*manager, &token)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(caller.space_id, workspace.id);
}

#[tokio::test]
async fn a_conversion_of_a_workspace_whose_agent_stopped_is_not_recorded() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let chat = ConvertedChat {
        agent: "claude".into(),
        execution: ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    let id = workspace.id.clone();

    let refused = (manager.store)
        .write(move |tx| crate::conversions::pending::record_chat_conversion(tx, &id, chat, false))
        .await
        .unwrap_err();

    assert!(
        format!("{refused:#}").contains("stopped meanwhile"),
        "{refused:#}"
    );
    assert!(!manager.spaces.converting(&workspace.id).await.unwrap());
}

#[tokio::test]
async fn a_workspace_built_on_after_the_command_keeps_its_worktree() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let base = manager
        .create_workspace(&repo.id, "base".into(), None, None, None)
        .await
        .unwrap();
    let stacked = manager
        .create_workspace(&repo.id, "stacked".into(), None, None, None)
        .await
        .unwrap();
    let chat = ConvertedChat {
        agent: "claude".into(),
        execution: ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    let selector = SpaceSelector::id(&stacked.id);
    (manager
        .spaces
        .set_base_workspace(&*manager, &selector, Some(base.id.to_string())))
    .await
    .unwrap();

    let refused = manager
        .spaces
        .convert_worktree_to_chat(&*manager, &base.id, &chat)
        .await
        .unwrap_err();

    assert!(
        format!("{refused:#}").contains("builds on its branch"),
        "{refused:#}"
    );
    assert!(base.path.exists());
    let kept = manager.spaces.find_space(&base.id).await.unwrap().unwrap();
    assert!(kept.worktree().is_some());
}

#[tokio::test]
async fn nothing_builds_on_a_workspace_that_becomes_a_chat() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let base = manager
        .create_workspace(&repo.id, "base".into(), None, None, None)
        .await
        .unwrap();
    let stacked = manager
        .create_workspace(&repo.id, "stacked".into(), None, None, None)
        .await
        .unwrap();
    let chat = ConvertedChat {
        agent: "claude".into(),
        execution: ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    let (id, pending) = (
        base.id.clone(),
        crate::conversions::Pending::Chat(crate::conversions::pending::ToChat {
            chat: Box::new(chat),
            held: false,
            leaving: None,
        }),
    );
    (manager.store)
        .write(move |tx| crate::conversions::pending::record(tx, &id, &pending))
        .await
        .unwrap();

    let selector = SpaceSelector::id(&stacked.id);
    let refused =
        (manager
            .spaces
            .set_base_workspace(&*manager, &selector, Some(base.id.to_string())))
        .await
        .unwrap_err();
    let created = manager
        .create_workspace(&repo.id, "on-base".into(), Some("base".into()), None, None)
        .await
        .unwrap();

    assert!(
        format!("{refused:#}").contains("becomes a chat"),
        "{refused:#}"
    );
    assert!(created.base_worktree.is_none());
}

#[tokio::test]
async fn a_failed_conversion_leaves_the_workspace_its_record_and_checkpoints() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let repo = registered(root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    std::fs::write(workspace.path.join("notes.txt"), "unsaved").unwrap();
    let chat = ConvertedChat {
        agent: "claude".into(),
        execution: ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    // Git refuses to remove a locked worktree, which fails the conversion
    // after its record is saved.
    let path = workspace.path.to_str().unwrap();
    git(&repo.path, &["worktree", "lock", path]);
    let converted = (manager
        .spaces
        .convert_worktree_to_chat(&*manager, &workspace.id, &chat))
    .await;
    git(&repo.path, &["worktree", "unlock", path]);
    assert!(converted.is_err());

    assert!(manager.spaces.removed_spaces().await.unwrap().is_empty());
    let checkpoints = manager
        .spaces
        .checkpoints(&SpaceSelector::id(&workspace.id), None)
        .await
        .unwrap()
        .unwrap();
    assert!(!checkpoints.is_empty());
}

#[tokio::test]
async fn only_a_conversion_that_restarts_its_agent_moves_it() {
    use crate::conversions::{Pending, pending};
    let manager = Fixture::new().await;
    let repo = registered(manager.root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    let id = workspace.id.clone();
    let moves = || manager.spaces.moves_agent(&id);
    let chat = ConvertedChat {
        agent: "claude".into(),
        execution: ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    let pending = Pending::Chat(crate::conversions::pending::ToChat {
        chat: Box::new(chat),
        held: false,
        leaving: None,
    });
    let space = id.clone();
    (manager.store)
        .write(move |tx| pending::record(tx, &space, &pending))
        .await
        .unwrap();
    assert!(moves().await.unwrap());

    let space = id.clone();
    (manager.store)
        .write(move |tx| pending::hold(tx, &space))
        .await
        .unwrap();
    assert!(!moves().await.unwrap());

    let space = id.clone();
    (manager.store)
        .write(move |db| pending::forget(db, &space))
        .await
        .unwrap();
    let moving = manager.spaces.relocating.mark(&id);
    assert!(moves().await.unwrap());
    drop(moving);
    assert!(!moves().await.unwrap());
}

#[tokio::test]
async fn converting_a_chat_refuses_it_as_no_workspace() {
    let manager = Fixture::new().await;
    let repo = registered(manager.root.path(), &manager).await;
    let talk = manager.chat("talk", "chat", Some(&repo), None).await;

    let refused = manager
        .spaces
        .remove_worked_worktree(&*manager, &talk.id)
        .await
        .unwrap_err();

    let reason = crate::refusal::Reason::of(&refused);
    assert_eq!(
        reason,
        Some(crate::refusal::Reason::NotFound),
        "{refused:#}"
    );
}

#[tokio::test]
async fn the_agent_a_conversion_restarts_is_admitted_before_the_conversion_ends() {
    use crate::conversions::pending;
    let manager = Fixture::new().await;
    let repo = registered(manager.root.path(), &manager).await;
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let (id, switch) = (workspace.id.clone(), pending::tests::to_agent());
    (manager.store)
        .write(move |tx| pending::record(tx, &id, &pending::Pending::Agent(switch)).map(drop))
        .await
        .unwrap();
    let waiting = (manager.spaces.ensure_takes_agents(&selector).await).unwrap_err();
    assert!(
        format!("{waiting:#}").contains("goes over to"),
        "{waiting:#}"
    );

    let id = workspace.id.clone();
    let restart = pending::Restart {
        execution: ExecutionId::generate(),
        origin: None,
    };
    (manager.store)
        .write(move |tx| pending::handed_over(tx, &id, Some(&restart)))
        .await
        .unwrap();

    manager.spaces.ensure_takes_agents(&selector).await.unwrap();
}
