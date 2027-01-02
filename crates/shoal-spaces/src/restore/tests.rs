use crate::git;
use crate::model::RemovedSpace;
use crate::model::{Checkpoint, EventCause};
use crate::refusal::Reason;
use crate::restore::*;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::workspace::checkpoints;
use futures_util::future::BoxFuture;
use shoal_core::test_support::stalls::guard;
use shoal_core::test_support::{commit, git, repository};
use shoal_daemon_base::Absent;
use shoal_daemon_base::callers::Access;
use shoal_ids::member_ids::MemberId;
use shoal_ids::move_tickets::MoveTicket;
use shoal_ids::space_ids::SpaceId;
use shoal_refs::BranchName;
use std::fs;

use crate::removal::{InspectionPolicy, UnsavedWork};
use shoal_core::repository::ChildRepository;
use shoal_protocol::space_names::SpaceSelector;

fn checkpoint_refs(repo: &std::path::Path) -> Vec<String> {
    let mut refs: Vec<String> = git(
        repo,
        &["for-each-ref", "--format=%(refname)", "refs/shoal/"],
    )
    .lines()
    .map(str::to_owned)
    .collect();
    refs.sort();
    refs
}

async fn removal_checkpoint(
    manager: &Fixture,
    workspace: &crate::model::Workspace,
) -> crate::model::Checkpoint {
    let cause = crate::model::CheckpointCause::Removal;
    (manager
        .spaces
        .checkpoint(&**manager, workspace, cause, None))
    .await
    .unwrap()
}

async fn record(manager: &Fixture, id: &str) -> Option<RemovedSpace> {
    super::records::stored(&manager.store.state(), &id.into())
}

#[tokio::test]
async fn removal_checkpoint_keeps_files_workspace_processes_write_as_they_stop() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let ready = root.path().join("ready");
    let mut process = tokio::process::Command::new("python3")
        .args([
            "-c",
            "import signal, sys, time\n\
             def stop(*_):\n    open(sys.argv[1], 'w').write('flushed\\n'); sys.exit(0)\n\
             signal.signal(signal.SIGTERM, stop)\n\
             open(sys.argv[2], 'w').close()\n\
             while True: time.sleep(1)",
        ])
        .arg(workspace.path.join("flushed"))
        .arg(&ready)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env(crate::env::SPACE, &workspace.id)
        .current_dir(root.path())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    guard("the workspace process's start", async {
        while !ready.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await;

    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();

    assert!(process.wait().await.unwrap().success());
    let removed = record(&manager, workspace.id.as_str()).await.unwrap();
    assert_eq!(
        git(
            &checkout,
            &[
                "show",
                &format!(
                    "{}:flushed",
                    removed.kept_worktree().unwrap().checkpoint.commit
                )
            ]
        ),
        "flushed\n"
    );
}

#[tokio::test]
async fn a_started_restore_keeps_expiry_from_its_record_checkpoints_and_files() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    fs::write(workspace.path.join("scratch"), "notes\n").unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();
    let id = workspace.id.clone();
    let worktree = workspace.repository.worktree.id.clone();
    let soon = crate::time::UnixTime::now() + RESTORE_CLAIM / 2;
    manager
        .store
        .write(move |db| {
            let mut removed = crate::restore::records::stored(&db.state(), &id).unwrap();
            removed.expires_at = soon;
            removed.kept_worktree_mut()?.checkpoint.expires_at = soon;
            crate::restore::records::record(db, &removed);
            for checkpoint in checkpoints::rows::of_worktree(&db.state(), &worktree) {
                let expires_at = soon;
                checkpoints::rows::put(
                    db,
                    &Checkpoint {
                        expires_at,
                        ..checkpoint
                    },
                );
            }
            shoal_store::test_support::seeds::removed_files(db, &id, soon);
            Ok(())
        })
        .await
        .unwrap();
    let floor = crate::time::UnixTime::now() + RESTORE_CLAIM;
    let claimed = manager
        .spaces
        .claim_removed_space(&manager.named("topic").await)
        .await
        .unwrap();
    assert!(claimed.expires_at >= floor);
    assert!(claimed.kept_worktree().unwrap().checkpoint.expires_at >= floor);
    let saved = record(&manager, workspace.id.as_str()).await.unwrap();
    assert_eq!(saved.expires_at, claimed.expires_at);
    assert_eq!(
        saved.kept_worktree().unwrap().checkpoint.expires_at,
        claimed.kept_worktree().unwrap().checkpoint.expires_at
    );
    let id = workspace.id.clone();
    let worktree = workspace.repository.worktree.id.clone();
    let (checkpoint_expiry, files_expiry): (crate::time::UnixTime, crate::time::UnixTime) = manager
        .store
        .read(move |db| {
            let [checkpoint] = checkpoints::rows::of_worktree(db.state(), &worktree)
                .try_into()
                .unwrap();
            let files = shoal_store::space_files::removed_files(db.state(), &id)
                .unwrap()
                .expires_at;
            Ok((checkpoint.expires_at, files))
        })
        .await
        .unwrap();
    assert_eq!(
        checkpoint_expiry,
        claimed.kept_worktree().unwrap().checkpoint.expires_at
    );
    assert!(files_expiry >= floor);
    manager
        .restore_workspace(&manager.named("topic").await)
        .await
        .unwrap();
}

#[tokio::test]
async fn restore_refuses_a_branch_in_use() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    fs::write(workspace.path.join("work"), "work\n").unwrap();
    commit(&workspace.path, "work");
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();
    git(&checkout, &["branch", "-D", "topic"]);
    manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    assert!(
        manager
            .restore_workspace(&manager.named("topic").await)
            .await
            .is_err()
    );
    assert_eq!(manager.spaces.removed_workspaces().await.unwrap().len(), 1);
}

#[tokio::test]
async fn restore_reopens_the_branch_of_a_workspace_removed_with_a_detached_head() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    fs::write(workspace.path.join("work"), "work\n").unwrap();
    commit(&workspace.path, "work");
    git(&workspace.path, &["checkout", "--detach"]);
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();

    let restored = manager
        .restore_workspace(&manager.named("topic").await)
        .await
        .unwrap();
    assert_eq!(
        restored
            .space
            .worktree()
            .unwrap()
            .branch()
            .map(BranchName::as_str),
        Some("topic")
    );
}

#[tokio::test]
async fn restore_reopens_a_head_its_branch_lost_on_a_branch_of_its_own() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let tip = git(&checkout, &["rev-parse", "topic"]);
    git(&workspace.path, &["checkout", "--detach"]);
    fs::write(workspace.path.join("work"), "work\n").unwrap();
    commit(&workspace.path, "work");
    let head = git(&workspace.path, &["rev-parse", "HEAD"]);
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();

    let restored = manager
        .restore_workspace(&manager.named("topic").await)
        .await
        .unwrap();
    let reopened = &restored.space.to_workspace().unwrap();
    assert_eq!(reopened.branch().map(BranchName::as_str), Some(&head[..7]));
    assert_eq!(git(&reopened.path, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&checkout, &["rev-parse", "topic"]), tip);
    assert_eq!(restored.warnings.len(), 1, "{:?}", restored.warnings);
}

#[tokio::test]
async fn a_failed_removal_keeps_its_checkpoint() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    fs::write(workspace.path.join("scratch"), "notes\n").unwrap();
    // Git refuses to remove a locked worktree, which fails the removal after
    // the checkpoint is saved.
    let path = workspace.path.to_str().unwrap();
    git(&checkout, &["worktree", "lock", path]);
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await;
    git(&checkout, &["worktree", "unlock", path]);
    assert!(removed.is_err());
    let record = record(&manager, workspace.id.as_str()).await.unwrap();
    assert_eq!(
        git(
            &checkout,
            &[
                "show",
                &format!(
                    "{}:scratch",
                    record.kept_worktree().unwrap().checkpoint.commit
                )
            ]
        ),
        "notes\n"
    );
    assert_eq!(
        checkpoint_refs(&checkout),
        [git::checkpoint::reference(
            &record.kept_worktree().unwrap().checkpoint.commit
        )]
    );
    assert!(
        manager
            .spaces
            .removed_workspaces()
            .await
            .unwrap()
            .is_empty(),
        "the workspace still exists"
    );
}

#[tokio::test]
async fn restore_keeps_worktree_labels_and_skips_setup_a_workspace_skipped() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let new = crate::workspace::NewWorkspace {
        options: crate::protocol::CreationOptions {
            skip_setup: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let workspace = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "topic".into(), None, new)
        .await
        .unwrap();
    let labels = shoal_protocol::labels::Labels::from(["benchmark".into()]);
    let change = shoal_protocol::labels::Change {
        add: labels.clone(),
        ..Default::default()
    };
    manager
        .spaces
        .edit_worktree_labels(workspace.repository.worktree.id.clone(), change)
        .await
        .unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();

    let restored = manager
        .restore_workspace(&manager.named("topic").await)
        .await
        .unwrap();
    let worktree = restored.space.worktree().unwrap();
    assert!(worktree.setup_skipped);
    let state = manager.store.state();
    let row = shoal_store::spaces::worktree_row(&state, &worktree.id).unwrap();
    assert_eq!(row.record.labels, labels);
    assert!(
        restored.space.labels.is_empty(),
        "{:?}",
        restored.space.labels
    );
}

#[tokio::test]
async fn restore_keeps_the_recorded_base_and_its_stack() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, "lower".into(), None, None, None)
        .await
        .unwrap();
    let upper = manager
        .create_workspace(&repo.id, "upper".into(), Some("lower".into()), None, None)
        .await
        .unwrap();
    assert_eq!(upper.checkout.base_ref(), Some("refs/heads/lower"));
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&upper.id),
            UnsavedWork::All,
            InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();
    manager
        .restore_workspace(&manager.named("upper").await)
        .await
        .unwrap();
    let restored = manager
        .spaces
        .workspace(&manager.named("upper").await)
        .await
        .unwrap();
    assert_eq!(restored.checkout.base_ref(), Some("refs/heads/lower"));
    assert_eq!(
        restored.base_writer().map(|base| base.name.as_str()),
        Some("lower")
    );
}

#[tokio::test]
async fn a_retried_removal_keeps_earlier_checkpoints_and_reuses_an_unchanged_one() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let save = async || {
        manager
            .spaces
            .save_removal_record(
                &*manager,
                &workspace.id,
                (
                    Some(removal_checkpoint(&manager, &workspace).await),
                    Vec::new(),
                ),
                EventCause::Manual,
            )
            .await
            .unwrap()
            .kept_worktree()
            .unwrap()
            .checkpoint
            .clone()
    };
    fs::write(workspace.path.join("first"), "first\n").unwrap();
    let first = save().await;
    fs::remove_file(workspace.path.join("first")).unwrap();
    fs::write(workspace.path.join("second"), "second\n").unwrap();
    let second = save().await;
    assert_eq!((first.number, second.number), (1.into(), 2.into()));
    assert_eq!(
        git(&checkout, &["show", &format!("{}:first", first.commit)]),
        "first\n"
    );
    assert_eq!(
        record(&manager, workspace.id.as_str())
            .await
            .unwrap()
            .kept_worktree()
            .unwrap()
            .checkpoint,
        second
    );
    let third = save().await;
    assert_eq!(third.number, second.number);
    let mut kept = vec![
        git::checkpoint::reference(&first.commit),
        git::checkpoint::reference(&second.commit),
    ];
    kept.sort();
    assert_eq!(checkpoint_refs(&checkout), kept);
}

#[tokio::test]
async fn restore_gives_the_workspace_the_files_the_removed_one_kept() {
    use crate::workspace_files::Attacher;
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let workspace = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "topic".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let file = root.path().join("notes.md");
    fs::write(&file, "notes").unwrap();
    let added = manager
        .spaces
        .add_attached_files(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            vec![file.into()],
            &Attacher::User,
        )
        .await
        .unwrap();
    let [added] = added.as_slice() else {
        panic!("{added:?}");
    };
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let listed = manager.spaces.kept_results().await.unwrap();
    let restored = manager
        .restore_workspace(&SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let id = SpaceSelector::id(&restored.space.id);

    manager.spaces.expire_results(&*manager).await.unwrap();
    let files = manager.spaces.attached_files(&id).await.unwrap();
    let [file] = files.as_slice() else {
        panic!("{files:?}");
    };
    assert_eq!(
        (&file.path().unwrap(), file.expires_at),
        (&added.path().unwrap(), None)
    );
    let state = manager.store.state();
    let parents: Vec<&SpaceId> = (shoal_store::space_files::files(&state).into_iter())
        .map(|file| &file.parent_id)
        .collect();
    assert_eq!(parents, [&parent.id]);
    let [listed] = listed.as_slice() else {
        panic!("{listed:?}");
    };
    assert!(
        !manager
            .spaces
            .delete_results_in(&*manager, listed, |_| true)
            .await
            .unwrap()
    );
    assert!(added.path().unwrap().exists());

    manager
        .spaces
        .remove_selected(&*manager, &id, UnsavedWork::All, InspectionPolicy::GitOnly)
        .await
        .unwrap();
    manager
        .store
        .write(|db| {
            shoal_store::test_support::seeds::expire_removed_files(db);
            Ok(())
        })
        .await
        .unwrap();
    manager.spaces.expire_results(&*manager).await.unwrap();
    assert!(!added.path().unwrap().exists());
    let removed_id = added.path().unwrap().ancestors().nth(3).unwrap();
    assert!(removed_id.ends_with(workspace.id.as_str()));
    assert!(!removed_id.exists());
}

#[tokio::test]
async fn a_scoped_caller_restores_only_below_a_parent_in_its_scope() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let top = manager
        .create_workspace(&repo.id, "top".into(), None, None, None)
        .await
        .unwrap();
    for id in [&child.id, &top.id] {
        let selector = SpaceSelector::id(id);
        (manager.spaces.remove_selected(
            &*manager,
            &selector,
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        ))
        .await
        .unwrap();
    }
    let caller = Caller {
        space_id: parent.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };

    let listed = manager
        .spaces
        .restorable_spaces(&*manager, &caller)
        .await
        .unwrap();
    let listed: Vec<_> = listed.iter().map(|removed| &removed.space_id).collect();
    assert_eq!(listed, [&child.id]);
    let refused =
        (manager
            .spaces
            .ensure_restorable_by(&*manager, &SpaceSelector::id(&top.id), &caller))
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains("the user's"), "{refused:#}");
    let selector = SpaceSelector::id(&child.id);
    manager
        .spaces
        .ensure_restorable_by(&*manager, &selector, &caller)
        .await
        .unwrap();
    manager
        .spaces
        .restore_space(&*manager, &selector, None, &caller)
        .await
        .unwrap();
    let id = child.id.clone();
    let below = manager
        .store
        .read(move |tx| crate::tree::parent_id(tx.state(), &id))
        .await
        .unwrap();
    assert_eq!(below, parent.id);
}

#[tokio::test]
async fn a_restored_workspace_goes_below_its_parent_while_that_exists() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let child_selector = SpaceSelector::id(&child.id);
    let remove = |selector: SpaceSelector| {
        let manager = manager.daemon.clone();
        async move {
            (manager.spaces.remove_selected(
                &*manager,
                &selector,
                UnsavedWork::All,
                InspectionPolicy::GitOnly,
            ))
            .await
            .unwrap();
        }
    };
    let parent_of = |id: SpaceId| {
        let manager = manager.daemon.clone();
        async move {
            (manager.store)
                .read(move |tx| crate::tree::parent_id(tx.state(), &id))
                .await
                .unwrap()
        }
    };
    remove(child_selector.clone()).await;
    let restored = manager.restore_workspace(&child_selector).await.unwrap();
    assert!(restored.warnings.is_empty(), "{:?}", restored.warnings);
    assert_eq!(parent_of(child.id.clone()).await, parent.id);

    remove(SpaceSelector::id(&parent.id)).await;
    let restored = manager.restore_workspace(&child_selector).await.unwrap();
    assert_eq!(restored.warnings.len(), 1, "{:?}", restored.warnings);
    for named in [parent.id.as_str(), "shoal reparent"] {
        let warning = &restored.warnings[0];
        assert!(warning.contains(named), "{warning}");
    }
    assert_eq!(parent_of(child.id.clone()).await, SpaceId::root());
    let removed = manager.spaces.removed_workspaces().await.unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].space_id, parent.id);
}

#[tokio::test]
async fn a_restored_workspace_keeps_the_priority_set_on_it() {
    use shoal_protocol::priority::Priority;
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "urgent".into(), None, None, None)
        .await
        .unwrap();
    let spaces = &manager.spaces;
    (spaces.give_priority(&workspace.id, Some(Priority::URGENT)))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    (spaces.remove_selected(
        &*manager.daemon,
        &selector,
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let removed = spaces.removed_workspaces().await.unwrap();
    assert_eq!(removed[0].priority, Some(Priority::URGENT));

    manager.restore_workspace(&selector).await.unwrap();
    let priority = spaces.priority_set_on(&workspace.id);
    assert_eq!(priority, Some(Priority::URGENT));
}

#[tokio::test]
async fn a_restore_whose_worktree_fails_finishes_and_retries_it_with_its_unsaved_files() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    fs::write(workspace.path.join("unsaved"), "kept").unwrap();
    let id = workspace.id.clone();
    (manager.store)
        .write(move |db| {
            crate::spaces::records::update_workspace(db, &id, |row| {
                row.builds_on = Some(crate::forge::numbers::PullNumber::new(5))
            });
            Ok(())
        })
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    manager
        .spaces
        .remove_selected(
            &*manager,
            &selector,
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let blocked = crate::stand_in::block_worktrees(&checkout);
    let restored = manager.restore_workspace(&selector).await.unwrap();
    drop(blocked);
    assert_eq!(restored.warnings.len(), 1, "{:?}", restored.warnings);
    assert!(record(&manager, workspace.id.as_str()).await.is_none());
    let restored = manager.spaces.workspace(&selector).await.unwrap();
    assert_eq!(restored.state, crate::state::WorkspaceState::Failed);
    assert!(restored.checkout.is_pending());
    assert_eq!(
        restored.builds_on,
        Some(crate::forge::numbers::PullNumber::new(5))
    );
    let created = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    let kept = fs::read_to_string(created.path.join("unsaved")).unwrap();
    assert_eq!(kept, "kept");
    assert_eq!(
        git(&created.path, &["branch", "--show-current"]).trim(),
        "topic"
    );
    manager.store.shutdown().await;
}

#[tokio::test]
async fn restore_refuses_a_record_whose_move_the_hub_cannot_settle() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.claims = Box::new(ClaimedBy(None));
    })
    .await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let removal = UnsavedWork::All;
    let inspection = InspectionPolicy::IncludeDirectoryProcesses;
    (manager
        .spaces
        .remove_selected(&*manager, &selector, removal, inspection))
    .await
    .unwrap();
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| {
            let moved = crate::removed_operations::RecordMove {
                ticket: "ticket".to_owned().into(),
                machine: "laptop".to_owned(),
                member: "machine-1".into(),
            };
            crate::removed_operations::delivering(tx, &id, &moved);
            crate::removed_operations::settling(tx, &id, &moved.ticket)
        })
        .await
        .unwrap();

    let refused = manager
        .spaces
        .restore_space(&*manager, &selector, None, Caller::root())
        .await
        .unwrap_err();

    assert_eq!(Reason::of(&refused), Some(Reason::MoveInProgress));
    assert!(record(&manager, workspace.id.as_str()).await.is_some());
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| crate::removed_operations::finish(tx, &id))
        .await
        .unwrap();
    manager
        .spaces
        .restore_space(&*manager, &selector, None, Caller::root())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_restore_repeats_no_claim_of_a_record_that_is_not_on_the_disk() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let inspection = InspectionPolicy::IncludeDirectoryProcesses;
    (manager.spaces)
        .remove_selected(&*manager, &selector, UnsavedWork::All, inspection)
        .await
        .unwrap();
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| {
            crate::removed_operations::claiming(tx, &id, &"ticket".to_owned().into());
            Ok(())
        })
        .await
        .unwrap();
    manager.store.fail_syncs();

    let refused = (manager.spaces)
        .restore_space(&*manager, &selector, None, Caller::root())
        .await;

    let error = refused.expect_err("the restore is refused");
    assert!(format!("{error:#}").contains("fails syncs"), "{error:#}");
    assert!(record(&manager, workspace.id.as_str()).await.is_some());
}

struct ClaimedBy(Option<MemberId>);

impl crate::daemon::Claims for ClaimedBy {
    fn claim_moved<'a>(
        &'a self,
        id: &'a SpaceId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<(), crate::daemon::ClaimFailure>> {
        crate::daemon::Claims::claim_moved(&Absent, id, ticket)
    }

    fn claim_space<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn claim_taken_over<'a>(
        &'a self,
        id: &'a SpaceId,
        package_sequence: u64,
    ) -> BoxFuture<'a, Result<(), crate::daemon::ClaimFailure>> {
        crate::daemon::Claims::claim_taken_over(&Absent, id, package_sequence)
    }

    fn settle_move<'a>(
        &'a self,
        _: &'a SpaceId,
        machine: &'a MemberId,
        _: &'a MoveTicket,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Box::pin(async move {
            let claimant = (self.0.as_ref()).context("the hub cannot be asked")?;
            Ok(machine == claimant)
        })
    }

    fn move_kept(&self) -> BoxFuture<'_, ()> {
        crate::daemon::Claims::move_kept(&Absent)
    }
}

#[tokio::test]
async fn restore_settles_a_record_move_with_the_machine_it_went_to_whatever_its_name() {
    let claimant = MemberId::from("machine-1");
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |daemon| {
        daemon.alone();
        daemon.claims = Box::new(ClaimedBy(Some(claimant.clone())));
    })
    .await;
    let repo = manager.repository("repo").await;
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let removal = UnsavedWork::All;
    let inspection = InspectionPolicy::IncludeDirectoryProcesses;
    (manager
        .spaces
        .remove_selected(&*manager, &selector, removal, inspection))
    .await
    .unwrap();
    let id = workspace.id.clone();
    (manager.store)
        .write(move |tx| {
            let moved = crate::removed_operations::RecordMove {
                ticket: "ticket".to_owned().into(),
                machine: "laptop".to_owned(),
                member: "machine-1".into(),
            };
            crate::removed_operations::delivering(tx, &id, &moved);
            crate::removed_operations::settling(tx, &id, &moved.ticket)
        })
        .await
        .unwrap();

    let refused = manager
        .spaces
        .restore_space(&*manager, &selector, None, Caller::root())
        .await
        .unwrap_err();

    assert_eq!(Reason::of(&refused), Some(Reason::NotFound));
    assert!(record(&manager, workspace.id.as_str()).await.is_none());
}

#[tokio::test]
async fn restore_waits_while_a_move_to_another_machine_claims_the_record() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let removal = UnsavedWork::All;
    let inspection = InspectionPolicy::IncludeDirectoryProcesses;
    (manager
        .spaces
        .remove_selected(&*manager, &selector, removal, inspection))
    .await
    .unwrap();
    let moving = (manager.spaces)
        .claim_removal_records([&workspace.id])
        .await
        .unwrap();

    let restore = manager
        .spaces
        .restore_space(&*manager, &selector, None, Caller::root());
    tokio::pin!(restore);
    tokio::select! {
        restored = &mut restore => panic!("restored a record a move claims: {restored:?}"),
        _ = guard("a refused claim", manager.spaces.claims.refused.notified()) => {}
    }
    assert!(record(&manager, workspace.id.as_str()).await.is_some());
    moving.release().await.unwrap();

    restore.await.unwrap();
    assert!(record(&manager, workspace.id.as_str()).await.is_none());
}

#[tokio::test]
async fn an_agent_takes_a_space_over_only_as_its_admin_permission_allows() {
    use crate::approvals::{Target, Undecided};
    use crate::config::permissions::PermissionKey;

    let caller = |space: &SpaceId| Caller {
        space_id: space.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.coordination.gate = Box::new(crate::stand_in::coordination::gate::Ungated);
    })
    .await;
    let master = manager.chat("master", "orchestrate", None, None).await;
    let worker = manager.chat("worker", "chat", None, Some(&master.id)).await;
    let elsewhere = SpaceSelector::id(&SpaceId::from("elsewhere".to_owned()));
    (manager
        .spaces
        .ensure_takeover_allowed(&*manager, Caller::root(), &elsewhere, None)
        .await)
        .unwrap();
    (manager
        .spaces
        .ensure_takeover_allowed(&*manager, &caller(&master.id), &elsewhere, None))
    .await
    .unwrap();
    let worker = caller(&worker.id);
    let asked = manager
        .spaces
        .ensure_takeover_allowed(&*manager, &worker, &elsewhere, None);
    let Undecided(request) = asked.await.unwrap_err().downcast::<Undecided>().unwrap();
    assert_eq!(request.target, Target::Action(PermissionKey::Admin));
}

#[tokio::test]
async fn a_top_level_chat_restores_only_with_permissions_the_caller_holds() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let given = crate::config::permissions::PermissionsConfig {
        admin: Some(crate::config::permissions::Acting::Direct),
        ..Default::default()
    };
    let chat = manager.given_chat("trusted", Some(&repo), given).await;
    remove(&manager, &chat.id).await;
    let reaching = Caller {
        granted: Some(shoal_protocol::approvals::Grant {
            key: None,
            control: vec![SpaceId::root()],
            read: Vec::new(),
            ..Default::default()
        }),
        ..Caller::of_space(manager.chat("lead", "chat", Some(&repo), None).await.id)
    };
    let selector = SpaceSelector::id(&chat.id);
    let restoring = manager
        .spaces
        .ensure_restorable_by(&*manager, &selector, &reaching);
    let refused = restoring.await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("permissions"),
        "{refused:#}"
    );
}

#[tokio::test]
async fn a_poll_during_relinking_cannot_clear_carried_issue_waits() {
    use crate::progress::assignments;
    use shoal_protocol::progress::{IssueWaits, KeptProgress};
    use shoal_protocol::state::BlockerKind;
    use shoal_protocol::time::UnixTime;

    let relinking = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    let barrier = relinking.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |daemon| {
        daemon.alone();
        daemon.links = Box::new(crate::stand_in::links::NothingLinked {
            relinking: Some(barrier.clone()),
            ..Default::default()
        });
    })
    .await;
    let repo = manager.repository("repo").await;
    let chat = manager.chat("implement", "worker", Some(&repo), None).await;
    remove(&manager, &chat.id).await;
    let issue = "https://forge.example/team/repo/issues/2";
    let target = "https://forge.example/team/repo/issues/1";
    let waits = IssueWaits::from([(issue.into(), vec![(BlockerKind::Issue, target.into())])]);
    let mut removed = record(&manager, chat.id.as_str()).await.unwrap();
    removed.links.issues.push(crate::model::LinkedItem {
        url: issue.parse().unwrap(),
        title: None,
    });
    removed.progress = Some(Box::new(KeptProgress {
        status: None,
        steps: Vec::new(),
        blockers: Vec::new(),
        ignored_dependencies: ["ignored".into()].into(),
        issue_waits: waits.clone(),
        updated_at: UnixTime::EPOCH,
    }));
    manager
        .store
        .write(move |tx| {
            records::record(tx, &removed);
            Ok(())
        })
        .await
        .unwrap();

    let poll = async {
        relinking.wait().await;
        let held = assignments::held_spaces(&manager.store.state());
        assert!(!held.contains(&chat.id), "{held:?}");
        relinking.wait().await;
    };
    tokio::join!(restore_chat(&manager, &chat.id), poll);
    assert_eq!(
        assignments::current(&manager.store.state(), &chat.id),
        waits
    );
}

async fn restore_chat(manager: &Fixture, id: &SpaceId) -> crate::model::RestoredSpace {
    let restored = (manager.spaces)
        .restore_space(&**manager, &SpaceSelector::id(id), None, Caller::root())
        .await
        .unwrap();
    assert!(restored.space.worktree().is_none(), "{restored:?}");
    restored
}

#[tokio::test]
async fn a_reader_stays_when_the_workspace_it_reads_goes_and_its_restore_brings_no_reading_back() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let workspace = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let reader = manager.reader_of(&selector, "review").await.unwrap();
    (manager.spaces.remove_selected(
        &*manager,
        &selector,
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    assert_eq!(manager.spaces.removed_spaces().await.unwrap().len(), 1);
    let reader = &reader.id;
    assert!(
        manager
            .spaces
            .space_by_id(reader)
            .await
            .unwrap()
            .accesses
            .is_empty()
    );

    manager.restore_workspace(&selector).await.unwrap();
    assert!(
        manager
            .spaces
            .space_by_id(reader)
            .await
            .unwrap()
            .accesses
            .is_empty()
    );
}

#[tokio::test]
async fn a_chat_without_a_repository_gets_back_the_session_files_its_root_dir_kept() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let removed = manager.chat("notes", "chat", None, None).await;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&removed.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let record = manager.spaces.removed_spaces().await.unwrap().remove(0);
    let contents = root.path().join("carried");
    std::fs::write(&contents, "{}\n").unwrap();
    let carried = shoal_protocol::transcripts::CarriedSessionFile {
        file: shoal_protocol::transcripts::SessionFile {
            agent: "claude".into(),
            session: "s1".into(),
            path: "project/s1.jsonl".into(),
            size: 3,
        },
        contents,
    };
    let record = manager
        .spaces
        .keep_imported_sessions(&*manager, record, std::slice::from_ref(&carried))
        .await
        .unwrap();
    let kept = record.clone();
    (manager.store)
        .write(move |db| {
            crate::restore::records::record(db, &kept);
            Ok(())
        })
        .await
        .unwrap();

    let restored = restore_chat(&manager, &removed.id).await;
    let [handed] = restored.session_files.as_slice() else {
        panic!("{:?}", restored.session_files);
    };
    assert_eq!(handed.file, carried.file);
    let root_dir = record.root_dir.clone().unwrap();
    assert!(handed.contents.starts_with(root_dir.join(".sessions")));
    assert_eq!(std::fs::read_to_string(&handed.contents).unwrap(), "{}\n");

    manager
        .spaces
        .drop_restored_sessions(&*manager, &SpaceSelector::id(&removed.id))
        .await
        .unwrap();
    assert!(!handed.contents.exists());
}

async fn remove(manager: &Fixture, id: &SpaceId) {
    (manager.spaces.remove_selected(
        &**manager,
        &SpaceSelector::id(id),
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
}

async fn removed_ids(manager: &Fixture) -> Vec<SpaceId> {
    let removed = manager.spaces.removed_spaces().await.unwrap();
    removed.into_iter().map(|record| record.space_id).collect()
}

#[tokio::test]
async fn a_disposable_chat_leaves_nothing_to_restore() {
    let manager = Fixture::new().await;
    let chat = manager.disposable_chat("scratch", None, None).await;
    assert!(
        manager
            .spaces
            .space_by_id(&chat.id)
            .await
            .unwrap()
            .disposable
    );

    remove(&manager, &chat.id).await;

    assert!(removed_ids(&manager).await.is_empty());
    let selector = SpaceSelector::id(&chat.id);
    let restored = (manager.spaces).restore_space(&*manager, &selector, None, Caller::root());
    assert!(restored.await.is_err());
}

#[tokio::test]
async fn a_disposable_chat_below_a_removed_parent_leaves_nothing_to_restore() {
    let manager = Fixture::new().await;
    let parent = manager.chat("lead", "chat", None, None).await;
    let chat = (manager.disposable_chat("scratch", None, Some(&parent.id))).await;
    let selector = SpaceSelector::id(&parent.id);
    let check = (manager
        .spaces
        .check_manual_removal(&*manager, &selector, false))
    .await;
    assert_eq!(
        check.unwrap().disposable_children,
        std::slice::from_ref(&chat.id)
    );

    remove(&manager, &parent.id).await;

    assert_eq!(removed_ids(&manager).await, [parent.id]);
    let selector = SpaceSelector::id(&chat.id);
    let restored = (manager.spaces).restore_space(&*manager, &selector, None, Caller::root());
    assert!(restored.await.is_err());
}

async fn with_unkeepable_launch(manager: &Fixture, chat: &SpaceId) {
    let mut removed = record(manager, chat.as_str()).await.unwrap();
    let launch = serde_json::json!({"launch": {"agent": "codex", "prompt": "Fix it"}});
    removed.launch = Some(serde_json::from_value(launch).unwrap());
    (manager.store)
        .write(move |db| {
            crate::restore::records::record(db, &removed);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_restore_stopped_after_it_recorded_the_space_leaves_no_record() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let chat = manager.chat("lead", "chat", Some(&repo), None).await;
    remove(&manager, &chat.id).await;
    with_unkeepable_launch(&manager, &chat.id).await;

    let selector = SpaceSelector::id(&chat.id);
    let restoring = (manager.spaces).restore_space(&*manager, &selector, None, Caller::root());
    restoring.await.unwrap_err();

    assert!(manager.spaces.find_space(&chat.id).await.unwrap().is_some());
    assert_eq!(record(&manager, chat.id.as_str()).await, None);
}

async fn removed_workspace_with(
    manager: &Fixture,
    repo: &crate::model::Repository,
    given: crate::config::permissions::PermissionsConfig,
) -> SpaceId {
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let id = workspace.id.clone();
    let mode = crate::config::modes::ModeName::from("review");
    (manager.store)
        .write(move |tx| crate::spaces::records::record_mode(tx, &id, &mode, &given))
        .await
        .unwrap();
    remove(manager, &workspace.id).await;
    workspace.id
}

#[tokio::test]
async fn a_restored_workspace_keeps_its_mode_and_permissions() {
    let manager = Fixture::new().await;
    let given = crate::config::permissions::PermissionsConfig {
        admin: Some(crate::config::permissions::Acting::Deny),
        ..Default::default()
    };
    let repo = manager.repository("repo").await;
    let id = removed_workspace_with(&manager, &repo, given).await;

    let restored = (manager.spaces)
        .restore_space(&*manager, &SpaceSelector::id(&id), None, Caller::root())
        .await
        .unwrap();
    let mode = restored.space.mode.as_ref().map(|mode| mode.as_str());
    assert_eq!((mode, restored.space.narrowing), (Some("review"), given));
}

#[tokio::test]
async fn a_workspace_restores_only_with_permissions_the_caller_holds() {
    let manager = Fixture::new().await;
    let given = crate::config::permissions::PermissionsConfig {
        admin: Some(crate::config::permissions::Acting::Direct),
        ..Default::default()
    };
    let repo = manager.repository("repo").await;
    let id = removed_workspace_with(&manager, &repo, given).await;
    let reaching = Caller {
        granted: Some(shoal_protocol::approvals::Grant {
            key: None,
            control: vec![SpaceId::root()],
            read: Vec::new(),
            ..Default::default()
        }),
        ..Caller::of_space(manager.chat("lead", "chat", Some(&repo), None).await.id)
    };

    let selector = SpaceSelector::id(&id);
    let restoring = manager
        .spaces
        .ensure_restorable_by(&*manager, &selector, &reaching);
    let refused = restoring.await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("permissions"),
        "{refused:#}"
    );
}

async fn chat_below_workspace(
    manager: &Fixture,
) -> (crate::model::Repository, SpaceId, crate::model::Space) {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    let parent = manager.create_workspace(&repo.id, "parent".into(), None, None, None);
    let parent = parent.await.unwrap().id;
    let chat = manager
        .chat("notes", "plan", Some(&repo), Some(&parent))
        .await;
    (repo, parent, chat)
}

#[tokio::test]
async fn a_restored_space_keeps_the_base_its_start_recorded() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let new = crate::chats::NewSpaceRecord {
        pooled: None,
        priority: None,
        disposable: false,
        name: "work".into(),
        agent: "claude".into(),
        mode: "worker".into(),
        narrowing: Default::default(),
        origin: None,
        parent: SpaceId::root(),
    };
    let with = crate::chats::StartedWith {
        worktree: crate::start_plan::Planned::Left {
            base: Some("release".into()),
        },
        ..Default::default()
    };
    let space = (manager.spaces).record_started_chat(&*manager, Some((&repo.id).into()), new, with);
    let space = space.await.unwrap();
    remove(&manager, &space.id).await;

    restore_chat(&manager, &space.id).await;
    let base = crate::spaces::start_base::of(&manager.store.state(), &space.id);
    assert_eq!(base.as_deref(), Some("release"));
}

#[tokio::test]
async fn a_removed_chat_comes_back_under_its_id_below_its_parent() {
    let manager = Fixture::new().await;
    let (_, parent, removed) = chat_below_workspace(&manager).await;
    remove(&manager, &removed.id).await;

    let chat = restore_chat(&manager, &removed.id).await.space;
    assert_eq!(chat.id, removed.id);
    assert_eq!(chat.name, removed.name);
    assert_eq!(chat.mode, removed.mode);
    assert!(!chat.space_state.runs());
    assert_eq!(chat.parent.map(|parent| parent.id), Some(parent));
    assert!(manager.spaces.removed_spaces().await.unwrap().is_empty());
    let id = chat.id.clone();
    let kinds = (manager.store)
        .read(move |db| shoal_store::test_support::journal::kinds(db, &id))
        .await
        .unwrap();
    assert_eq!(kinds.last().map(String::as_str), Some("restored"));
}

#[tokio::test]
async fn a_removed_chat_keeps_a_record_of_how_and_where_it_ran() {
    let manager = Fixture::new().await;
    let (repo, parent, removed_chat) = chat_below_workspace(&manager).await;
    remove(&manager, &removed_chat.id).await;

    let removed = manager.spaces.removed_spaces().await.unwrap();
    let [record] = removed.as_slice() else {
        panic!("{removed:?}");
    };
    assert_eq!(record.space_id, removed_chat.id);
    assert_eq!(record.repository_id, Some(repo.id.clone()));
    assert_eq!(record.parent.id, parent);
    assert_eq!(record.cause, EventCause::Manual);
    assert!(record.expires_at > crate::time::UnixTime::now());
    assert!(record.worktree.is_none(), "{record:?}");
    assert_eq!(record.mode.as_ref().map(|mode| mode.as_str()), Some("plan"));
    assert!(
        manager
            .spaces
            .removed_workspaces()
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_refused_parent_keeps_the_chat_removed_until_restored_at_the_top_level() {
    let manager = Fixture::new().await;
    let (_, parent, chat) = chat_below_workspace(&manager).await;
    remove(&manager, &chat.id).await;
    let selector = SpaceSelector::id(&chat.id);
    let restore = async |named: SpaceSelector| {
        manager
            .spaces
            .restore_space(&*manager, &selector, Some(&named), Caller::root())
            .await
    };
    let other = manager.repository("other").await;
    let outside = manager.chat("other", "chat", Some(&other), None).await;
    let error = restore(SpaceSelector::id(&outside.id)).await.unwrap_err();
    assert!(
        error.to_string().contains("another repository"),
        "{error:#}"
    );
    restore(SpaceSelector::id(&chat.id)).await.unwrap_err();
    {
        let _held = manager.spaces.space_removals.reserve(&parent).unwrap();
        let error = restore(SpaceSelector::id(&parent)).await.unwrap_err();
        assert!(error.to_string().contains("removal"), "{error:#}");
    }
    let moving = parent.clone();
    manager
        .store
        .write(move |tx| crate::spaces::export::records::tests::moving(tx, &moving))
        .await
        .unwrap();
    let error = restore(SpaceSelector::id(&parent)).await.unwrap_err();
    assert!(error.to_string().contains("move"), "{error:#}");
    let restored = restore(SpaceSelector::parse("0").unwrap()).await.unwrap();
    assert_eq!(restored.space.parent.unwrap().id, SpaceId::root());
    assert_eq!(restored.removed.parent.id, parent);
}

#[tokio::test]
async fn import_keeps_the_chosen_parent_for_retry_if_it_disappears_after_validation() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let parent = manager.chat("parent", "chat", Some(&repo), None).await;
    let chat = manager.chat("notes", "chat", Some(&repo), None).await;
    remove(&manager, &chat.id).await;
    let selector = SpaceSelector::id(&chat.id);
    let mut import = SpaceImport {
        notice_sequence: Default::default(),
        threads: Vec::new(),
        files: Vec::new(),
        heard: Default::default(),
        repository: Some((&repo.id).into()),
        bundle: None,
        prerequisite: None,
        watches: None,
        space: manager.spaces.removed_space(&selector).await.unwrap(),
        copy: false,
        session_files: Vec::new(),
        copies: Default::default(),
        recorded: Default::default(),
        claim: crate::transfer::Claim::Plain,
    };
    import.space.completed = true;
    let named = SpaceSelector::id(&parent.id);
    let chosen = manager
        .spaces
        .chosen_parent(
            &*manager,
            &named,
            ChildRepository::Local(Some(&repo.id)),
            Some(&chat.id),
        )
        .await
        .unwrap();
    remove(&manager, &parent.id).await;

    let error = manager
        .spaces
        .import_below(&*manager, import, Some(chosen))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("retry"), "{error:#}");
    let kept = manager.spaces.removed_space(&selector).await.unwrap();
    assert_eq!(kept.parent.id, parent.id);
    assert!(!kept.completed);
    restore_chat(&manager, &parent.id).await;
    let reopened = restore_chat(&manager, &chat.id).await;
    assert_eq!(reopened.space.parent.unwrap().id, parent.id);
}

fn branches(repo: &std::path::Path) -> Vec<String> {
    let listed = git(repo, &["branch", "--format=%(refname:short)"]);
    let mut branches: Vec<String> = listed.lines().map(str::to_owned).collect();
    branches.sort();
    branches
}

async fn disposable_package(manager: &Fixture) -> (std::path::PathBuf, RemovedSpace) {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    fs::write(workspace.path.join("unsaved"), "kept").unwrap();
    remove(manager, &workspace.id).await;
    let mut packaged = record(manager, workspace.id.as_str()).await.unwrap();
    packaged.disposable = true;
    let kept = packaged.clone();
    (manager.store)
        .write(move |db| {
            super::records::record(db, &kept);
            Ok(())
        })
        .await
        .unwrap();
    (checkout, packaged)
}

#[tokio::test]
async fn a_disposable_workspace_restores_disposable_on_a_branch_of_its_own() {
    let manager = Fixture::new().await;
    let (checkout, packaged) = disposable_package(&manager).await;
    // A branch of the record's name here, even at the packaged HEAD, may be
    // the user's.
    let head = packaged.kept_worktree().unwrap().checkpoint.head.as_str();
    git(&checkout, &["branch", "topic", head]);

    let selector = SpaceSelector::id(&packaged.space_id);
    let restored = manager.restore_workspace(&selector).await.unwrap();

    let reopened = manager.spaces.workspace(&selector).await.unwrap();
    assert!(reopened.disposable);
    assert_eq!(reopened.branch().map(BranchName::as_str), Some("topic-2"));
    assert_eq!(restored.warnings.len(), 1, "{:?}", restored.warnings);
    let kept = fs::read_to_string(reopened.path.join("unsaved")).unwrap();
    assert_eq!(kept, "kept");
    remove(&manager, &packaged.space_id).await;
    assert!(removed_ids(&manager).await.is_empty());
    assert_eq!(branches(&checkout), ["main", "topic"]);
    assert_eq!(git(&checkout, &["rev-parse", "topic"]).trim(), head);
}

#[tokio::test]
async fn a_retried_disposable_restore_takes_the_branch_its_first_try_made() {
    let manager = Fixture::new().await;
    let (checkout, packaged) = disposable_package(&manager).await;
    let selector = SpaceSelector::id(&packaged.space_id);
    let blocked = crate::stand_in::block_worktrees(&checkout);
    let restored = manager.restore_workspace(&selector).await.unwrap();
    drop(blocked);
    assert_eq!(restored.warnings.len(), 1, "{:?}", restored.warnings);
    let made = branches(&checkout);
    assert_eq!(made, ["main", "topic"]);

    let created = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();

    assert_eq!(branches(&checkout), made);
    let current = git(&created.path, &["branch", "--show-current"]);
    assert_eq!(current.trim(), "topic");
    assert!(created.disposable);
}

async fn packaged_disposable_chat(manager: &Fixture, agent_started: bool) -> SpaceId {
    let repo = manager.repository("repo").await;
    let chat = manager.disposable_chat("scratch", Some(&repo), None).await;
    let mut packaged = (manager.spaces)
        .present_removal_record(&**manager, &chat.id, None, EventCause::Manual)
        .await
        .unwrap();
    packaged.agent_started = agent_started;
    remove(manager, &chat.id).await;
    (manager.store)
        .write(move |db| {
            super::records::record(db, &packaged);
            Ok(())
        })
        .await
        .unwrap();
    chat.id
}

#[tokio::test]
async fn a_disposable_chat_restored_from_its_package_stays_disposable() {
    let manager = Fixture::new().await;
    let chat = packaged_disposable_chat(&manager, false).await;

    let restored = restore_chat(&manager, &chat).await;

    assert!(restored.space.disposable);
    remove(&manager, &chat).await;
    assert!(removed_ids(&manager).await.is_empty());
}

#[tokio::test]
async fn a_disposable_chat_whose_restore_stopped_leaves_nothing_to_restore() {
    let manager = Fixture::new().await;
    let chat = packaged_disposable_chat(&manager, false).await;
    with_unkeepable_launch(&manager, &chat).await;

    let selector = SpaceSelector::id(&chat);
    let restoring = (manager.spaces).restore_space(&*manager, &selector, None, Caller::root());
    restoring.await.unwrap_err();

    assert!(manager.spaces.space_by_id(&chat).await.unwrap().disposable);
    remove(&manager, &chat).await;
    assert!(removed_ids(&manager).await.is_empty());
}

async fn start_agent(manager: &Fixture, id: &SpaceId) {
    let agent = serde_json::json!({
        "name": "claude", "execution_id": null, "mode": "chat", "exit_code": null,
    });
    let kind = shoal_protocol::events::EventKind::AgentStarted;
    let agent = serde_json::from_value(agent).unwrap();
    shoal_daemon_base::events::record_agent(&manager.store, id, kind, agent).await;
}

#[tokio::test]
async fn a_package_marks_whether_an_agent_started_in_its_space() {
    let manager = Fixture::new().await;
    let started = manager.disposable_chat("started", None, None).await.id;
    let idle = manager.disposable_chat("idle", None, None).await.id;
    start_agent(&manager, &started).await;

    let packaged = async |id: &SpaceId| {
        let packaging =
            manager
                .spaces
                .present_removal_record(&*manager, id, None, EventCause::Manual);
        packaging.await.unwrap().agent_started
    };

    assert!(packaged(&started).await);
    assert!(!packaged(&idle).await);
}

#[tokio::test]
async fn a_disposable_chat_restored_from_a_package_an_agent_started_in_tells_of_its_removal() {
    let manager = Fixture::new().await;
    let chat = packaged_disposable_chat(&manager, true).await;
    with_unkeepable_launch(&manager, &chat).await;

    let selector = SpaceSelector::id(&chat);
    let restoring = (manager.spaces).restore_space(&*manager, &selector, None, Caller::root());
    restoring.await.unwrap_err();

    let restored = manager.spaces.space_by_id(&chat).await.unwrap();
    assert!(!manager.spaces.wrote_nothing_elsewhere(&restored).await);
    let packaging =
        (manager.spaces).present_removal_record(&*manager, &chat, None, EventCause::Manual);
    assert!(packaging.await.unwrap().agent_started);
}

async fn removal_told(agent_started: bool) -> (SpaceId, Vec<SpaceId>) {
    use shoal_protocol::hub::notices::{Notice, ThreadChange};
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let notices = told.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        supplied.alone();
        supplied.notices = notices.clone();
    })
    .await;
    let chat = packaged_disposable_chat(&manager, agent_started).await;
    restore_chat(&manager, &chat).await;
    remove(&manager, &chat).await;

    let closed = told
        .lock()
        .unwrap()
        .iter()
        .filter_map(|notice| match notice {
            Notice::Threads {
                opener,
                change: ThreadChange::Removed { .. },
                ..
            } => Some(opener.clone()),
            _ => None,
        })
        .collect();
    (chat, closed)
}

#[tokio::test]
async fn removing_a_disposable_chat_restored_from_a_package_an_agent_started_in_tells_other_machines()
 {
    let (chat, closed) = removal_told(true).await;

    assert_eq!(closed, [chat]);
}

#[tokio::test]
async fn removing_a_disposable_chat_restored_from_a_package_no_agent_started_in_tells_none() {
    let (_, closed) = removal_told(false).await;

    assert!(closed.is_empty(), "{closed:?}");
}

#[tokio::test]
async fn a_restored_workspace_takes_the_seed_only_when_its_mode_builds() {
    use crate::stand_in::{Supplied, seeds::Recorded};
    let recorded = Recorded::default();
    let seeds = recorded.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        Supplied::alone(supplied);
        supplied.seeds = Box::new(seeds.clone());
    })
    .await;
    let repo = manager.repository("repo").await;
    let mut removed = Vec::new();
    for (branch, mode) in [("read", "review"), ("built", "worker")] {
        let workspace = (manager.create_workspace(&repo.id, branch.into(), None, None, None))
            .await
            .unwrap();
        let (id, mode) = (
            workspace.id.clone(),
            crate::config::modes::ModeName::from(mode),
        );
        (manager.store)
            .write(move |tx| {
                crate::spaces::records::record_mode(tx, &id, &mode, &Default::default())
            })
            .await
            .unwrap();
        remove(&manager, &workspace.id).await;
        removed.push(workspace);
    }
    recorded.starts.lock().unwrap().clear();

    for workspace in &removed {
        let selector = SpaceSelector::id(&workspace.id);
        (manager.spaces)
            .restore_space(&*manager, &selector, None, Caller::root())
            .await
            .unwrap();
    }

    let seeded: Vec<_> = (recorded.starts.lock().unwrap().iter())
        .map(|(worktree, _)| worktree.clone())
        .collect();
    let [read, built] = &removed[..] else {
        unreachable!()
    };
    assert_eq!(seeded, std::slice::from_ref(&built.repository.worktree.id));
    assert_ne!(read.repository.worktree.id, built.repository.worktree.id);
}
