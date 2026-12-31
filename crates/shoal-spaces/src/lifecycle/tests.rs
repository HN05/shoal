use crate::lifecycle::worktree::removal_options;
use crate::lifecycle::*;
use crate::stand_in::{CONFIG, Fixture, Supplied};
use shoal_core::test_support::stalls::guard;
use shoal_core::test_support::{assert_held, git, held_child, install_hook_script, repository};
use shoal_protocol::state::ExecutionState;
use shoal_store::test_support::seeds;

use crate::model::EventCause;
use crate::paths::StateFiles;
use crate::{
    cleanup::{Rule, Snapshot},
    events::EventKind,
    git::{
        self,
        worktree::{BranchRemoval, FileRemoval},
    },
    model::{CleanupReason, Workspace},
    process::identity,
    removal::{InspectionPolicy, NOTHING, UnsavedWork},
    state::WorkspaceState,
    workspace_files::Attacher,
};
use shoal_protocol::assignments::Done;
use shoal_protocol::log::{LogEntry, LogFilter};
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;
use std::{fs, path::PathBuf};

pub(super) async fn fixture() -> (Fixture, Workspace) {
    fixture_supplying(Supplied::alone).await
}

pub(super) async fn fixture_supplying(
    supply: impl Fn(&mut Supplied) + Send + Sync + 'static,
) -> (Fixture, Workspace) {
    let manager = Fixture::supplying(CONFIG, supply).await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "policy".into(), None, None, None)
        .await
        .unwrap();
    (manager, workspace)
}

pub(super) async fn fixture_with_removal_hook(script: &str) -> (Fixture, Workspace) {
    fixture_with_hook("hooks.pre_remove", |_| script.to_owned()).await
}

pub(super) async fn removal_entries(
    manager: &Fixture,
    space: &SpaceSelector,
) -> Vec<(EventKind, Option<EventCause>)> {
    let entries = manager
        .space_log(space, LogFilter::Entries, 50)
        .await
        .unwrap();
    entries
        .into_iter()
        .filter_map(|entry| match entry {
            LogEntry::Event(event) => Some((event.details.kind(), event.details.cause)),
            _ => None,
        })
        .filter(|(kind, _)| matches!(kind, EventKind::RemovalStarted | EventKind::Retained))
        .collect()
}

pub(super) async fn fixture_with_hook(
    key: &str,
    script: impl FnOnce(&std::path::Path) -> String,
) -> (Fixture, Workspace) {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let hook = root.path().join("remove-hook.sh");
    let script = script(root.path());
    install_hook_script(&hook, &format!("set -eu\n{script}\n"));
    fs::write(
        path.join(".shoal.toml"),
        format!("{key} = '{}'\n", hook.display()),
    )
    .unwrap();
    fs::write(path.join(".gitignore"), "ignored/\n").unwrap();
    git(&path, &["add", ".gitignore"]);
    crate::stand_in::commit(&path, ".shoal.toml");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "policy".into(), None, None, None)
        .await
        .unwrap();
    (manager, workspace)
}

fn workspace_process(root: &std::path::Path, workspace: &str) -> tokio::process::Child {
    crate::stand_in::spawn_marked_child(
        crate::stand_in::marked_child()
            .env_clear()
            .env(crate::env::SPACE, workspace)
            .current_dir(root)
            .process_group(0),
    )
}

/// Built output is ignored, as `target/` is, so the worktree stays clean and no
/// checkpoint keeps the program.
fn build_program(workspace: &crate::model::Workspace) -> std::path::PathBuf {
    let common = git(&workspace.path, &["rev-parse", "--git-common-dir"]);
    let exclude = workspace.path.join(common.trim()).join("info/exclude");
    fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    fs::write(&exclude, "built\n").unwrap();
    let built = workspace.path.join("built");
    crate::stand_in::copy_test_binary(&built);
    built
}

async fn workspace_of_kind(disposable: bool) -> (Fixture, Workspace) {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let new = crate::workspace::NewWorkspace {
        options: crate::protocol::CreationOptions {
            disposable,
            ..Default::default()
        },
        ..Default::default()
    };
    let workspace = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "scratch".into(), None, new)
        .await
        .unwrap();
    (manager, workspace)
}

async fn disowned_workspace(disposable: bool) -> (Fixture, Workspace) {
    let (manager, workspace) = workspace_of_kind(disposable).await;
    let _root = &manager.root;
    let admin_dir = git(&workspace.path, &["rev-parse", "--absolute-git-dir"]);
    fs::remove_dir_all(admin_dir.trim_end()).unwrap();
    (manager, workspace)
}

async fn remove_kept_leftover(manager: &Fixture, workspace: &Workspace) {
    fs::write(workspace.path.join("notes.md"), "notes\n").unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let check = manager
        .spaces
        .check_manual_removal(&**manager, &selector, true)
        .await
        .unwrap();
    let worktree = check.worktree.as_ref().unwrap();
    assert!(worktree.disowned && worktree.unsaved_files_archived);
    assert_eq!(worktree.changed_files, ["?? notes.md"]);
    (manager.spaces.remove_selected(
        &**manager,
        &selector,
        NOTHING.clone(),
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap_err();
    assert!(workspace.path.exists());
    let unsaved = UnsavedWork::confirming(&check);
    (manager
        .spaces
        .remove_selected(&**manager, &selector, unsaved, InspectionPolicy::GitOnly))
    .await
    .unwrap();
    assert!(!workspace.path.exists());
    let removed = manager.spaces.removed_space(&selector).await.unwrap();
    let commit = &removed.worktree.as_deref().unwrap().checkpoint.commit;
    let repo = manager
        .find_repository(workspace.repository_id())
        .await
        .unwrap();
    let kept = git(&repo.path, &["show", &format!("{commit}:notes.md")]);
    assert_eq!(kept, "notes\n");
}

async fn cut_short_removal(
    manager: &Fixture,
    workspace: &Workspace,
    failure: Option<&str>,
) -> PathBuf {
    let link = fs::read_to_string(workspace.path.join(".git")).unwrap();
    let admin_dir = workspace.checkout.git_dir().unwrap().to_owned();
    let marker = serde_json::json!({"link": link, "deleted_before": []});
    fs::write(admin_dir.join("shoal-removal"), marker.to_string()).unwrap();
    fs::remove_file(workspace.path.join("tracked")).unwrap();
    if let Some(error) = failure {
        if error.starts_with(STOPPED_REMOVAL) {
            fs::remove_file(workspace.path.join(".git")).unwrap();
        }
        (manager
            .spaces
            .set_state(&workspace.id, WorkspaceState::Failed, Some(error.into())))
        .await
        .unwrap();
    }
    admin_dir
}

const DAEMON_STOPPED: &str = "removal stopped when the daemon stopped";

async fn check_deletions_kept(failure: Option<&str>) {
    let (manager, workspace) = fixture().await;
    let admin_dir = cut_short_removal(&manager, &workspace, failure).await;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            NOTHING.clone(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap_err();
    assert!(!workspace.path.join("tracked").exists());
    assert!(!admin_dir.join("shoal-removal").exists());
}

async fn failed_checkout() -> (Fixture, Workspace) {
    let (manager, workspace) = disowned_workspace(true).await;
    let _root = &manager.root;
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_store::test_support::lifecycles::put_workspace(db, &id, WorkspaceState::Failed)?;
            let state = db.state();
            let workspace = shoal_store::spaces::workspace_row(&state, &id);
            let base = workspace.and_then(|workspace| workspace.base().cloned());
            crate::workspace::creation::pending::rows::cut_short(db, &id, base)
        })
        .await
        .unwrap();
    (manager, workspace)
}

async fn retains_unproven(manager: &Fixture, workspace: &Workspace) {
    let error = manager
        .spaces
        .remove_selected(
            &**manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap_err();
    let path = workspace.path.to_str().unwrap();
    assert!(format!("{error:#}").contains(path), "{error:#}");
    assert!(workspace.path.exists());
    assert!(
        manager
            .spaces
            .find_space(&workspace.id)
            .await
            .unwrap()
            .is_some()
    );
}
#[tokio::test]
async fn removal_check_counts_only_its_executions_without_inspection_details() {
    for missing in [false, true] {
        let (manager, workspace) = fixture().await;
        let other = manager
            .create_workspace(workspace.repository_id(), "other".into(), None, None, None)
            .await
            .unwrap();
        if missing {
            fs::remove_dir_all(&workspace.path).unwrap();
        }
        let other_id = other.id;
        manager
            .store
            .write(move |db| seeds::bare_execution(db, "other", &other_id, ExecutionState::Running))
            .await
            .unwrap();
        let check = manager
            .spaces
            .check_removal(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                InspectionPolicy::GitOnly,
            )
            .await
            .unwrap();
        assert_eq!(check.running_commands, 0);
        assert!(check.safe());

        let id = workspace.id.clone();
        manager
            .store
            .write(move |db| {
                seeds::bare_execution(db, "running", &id, ExecutionState::Running)?;
                seeds::bare_execution(db, "unknown", &id, ExecutionState::Unknown)?;
                Ok(())
            })
            .await
            .unwrap();
        let check = manager
            .spaces
            .check_removal(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                InspectionPolicy::GitOnly,
            )
            .await
            .unwrap();
        assert_eq!(check.running_commands, 2);
        assert!(!check.safe());
    }
}

#[tokio::test]
async fn deleted_removal_checks_executions_without_inspection_details() {
    for has_executions in [false, true] {
        let (manager, workspace) = fixture().await;
        if has_executions {
            let id = workspace.id.clone();
            manager
                .store
                .write(move |db| seeds::bare_execution(db, "unknown", &id, ExecutionState::Unknown))
                .await
                .unwrap();
        }
        fs::remove_dir_all(&workspace.path).unwrap();
        let result = manager
            .spaces
            .remove_deleted(&*manager, &workspace.id)
            .await;
        if has_executions {
            assert!(result.is_err());
            assert!(
                manager
                    .spaces
                    .workspace_has_executions(&workspace.id)
                    .await
                    .unwrap()
            );
        } else {
            let result = result.unwrap().worktree.unwrap();
            assert!(result.removed);
            assert!(!result.branch_outcome.is_deleted());
        }
        assert_eq!(
            manager.spaces.workspace_by_id(&workspace.id).await.is_ok(),
            has_executions
        );
    }
}

#[tokio::test]
async fn lifecycle_reservation_returns_replaced_state() {
    let (manager, workspace) = fixture().await;
    manager
        .spaces
        .set_state(&workspace.id, WorkspaceState::Failed, None)
        .await
        .unwrap();

    let reserved = manager
        .spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Removing)
        .await
        .unwrap();

    assert_eq!(reserved.previous(), WorkspaceState::Failed);
    let state = || async {
        let workspace = manager.spaces.workspace_by_id(&workspace.id).await;
        workspace.unwrap().state
    };
    assert_eq!(state().await, WorkspaceState::Removing);
    (manager.spaces.release_lifecycle(reserved, None))
        .await
        .unwrap();
    assert_eq!(state().await, WorkspaceState::Failed);
}

#[tokio::test]
async fn lifecycle_check_refuses_what_reserving_would_and_reserves_nothing() {
    let (manager, workspace) = fixture().await;
    let hook = (manager.spaces.claims)
        .space_resources(
            [&workspace.id],
            shoal_daemon_base::claims::ClaimMode::Exclusive,
        )
        .await
        .unwrap();

    assert!(manager.spaces.check_lifecycle(&workspace.id).await.is_err());
    hook.release().await.unwrap();
    manager.spaces.check_lifecycle(&workspace.id).await.unwrap();
    assert_eq!(
        manager
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .unwrap()
            .state,
        WorkspaceState::Ready
    );
    let _held = manager
        .spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Stopping)
        .await
        .unwrap();
    assert!(manager.spaces.check_lifecycle(&workspace.id).await.is_err());
}

#[tokio::test]
async fn the_users_removal_takes_a_workspace_whose_setup_never_started() {
    let (manager, workspace) = fixture().await;
    manager
        .spaces
        .set_state(&workspace.id, WorkspaceState::Preparing, None)
        .await
        .unwrap();
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| seeds::bare_execution(db, "setup", &id, ExecutionState::Running))
        .await
        .unwrap();
    let selected = SpaceSelector::id(&workspace.id);
    let remove = || {
        manager.spaces.remove_selected(
            &*manager,
            &selected,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
    };
    assert!(remove().await.is_err());
    assert_eq!(
        manager
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .unwrap()
            .state,
        WorkspaceState::Preparing
    );

    manager
        .store
        .write(|db| {
            shoal_store::test_support::seeds::ended_execution(db, &"setup".into())?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(remove().await.unwrap().removed);
    assert!(!workspace.path.exists());
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_err());
}

#[tokio::test]
async fn removal_waiting_for_creation_keeps_what_creation_recorded() {
    let (manager, workspace) = fixture().await;
    let base = workspace.checkout.base().cloned();
    assert!(base.as_ref().is_some_and(|base| base.reference.is_some()));
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let (id, worktree) = (
        workspace.id.clone(),
        workspace.repository.worktree.id.clone(),
    );
    let (creating, ()) = manager
        .spaces
        .claims
        .try_take_recorded(
            Wanted::exclusive(ClaimKind::Creation, [&worktree]),
            move |db, _| {
                shoal_store::test_support::lifecycles::put_workspace(
                    db,
                    &id,
                    WorkspaceState::Preparing,
                )?;
                crate::workspace::creation::pending::rows::cut_short(db, &id, None)?;
                Ok(Some(()))
            },
        )
        .await
        .unwrap()
        .expect("creation was unclaimed");
    let removal = tokio::spawn({
        let manager = manager.daemon.clone();
        let id = workspace.id.clone();
        async move {
            manager
                .spaces
                .remove_selected(
                    &*manager,
                    &SpaceSelector::id(&id),
                    UnsavedWork::default(),
                    InspectionPolicy::GitOnly,
                )
                .await
        }
    });
    guard(
        "the removal at the creation claim",
        manager.spaces.claims.refused.notified(),
    )
    .await;
    let (id, recorded) = (workspace.id.clone(), base.clone().unwrap());
    manager
        .store
        .write(move |db| {
            crate::spaces::records::update_workspace(db, &id, |row| {
                row.set_base(recorded.into());
            });
            Ok(())
        })
        .await
        .unwrap();
    creating.release().await.unwrap();

    assert!(removal.await.unwrap().unwrap().removed);
    let removed = manager.spaces.removed_workspaces().await.unwrap();
    let removed = removed
        .iter()
        .find(|removed| removed.space_id == workspace.id)
        .unwrap();
    assert_eq!(removed.kept_worktree().unwrap().base, base);
}

#[tokio::test]
async fn idle_removal_rechecks_head_and_ignored_activity_after_hooks() {
    for script in [
        "git commit --allow-empty -m 'hook work'",
        "git reset --hard HEAD^",
        "mkdir -p ignored; echo activity > ignored/new",
    ] {
        let (manager, workspace) = fixture_with_removal_hook(script).await;
        let snapshot = manager
            .spaces
            .cleanup_snapshot(&*manager, &workspace.id)
            .await
            .unwrap()
            .unwrap();
        assert!(
            manager
                .spaces
                .remove_idle(&*manager, &SpaceSelector::id(&workspace.id), snapshot)
                .await
                .is_err()
        );
        assert!(workspace.path.exists());
        assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_ok());
        assert!(!git(&workspace.path, &["rev-parse", "refs/heads/policy"]).is_empty());
    }
}

#[tokio::test]
async fn unattended_removal_refuses_retention_its_sweep_missed() {
    let (manager, workspace) = fixture().await;
    let snapshot = manager
        .spaces
        .cleanup_snapshot(&*manager, &workspace.id)
        .await
        .unwrap()
        .unwrap();
    manager.ask(&workspace.id, "Keep it?").await;
    let removal = Removal::Automatic {
        snapshot,
        cause: EventCause::Idle,
    };
    assert!(
        manager
            .spaces
            .remove(&*manager, &SpaceSelector::id(&workspace.id), removal)
            .await
            .is_err()
    );
    assert!(workspace.path.exists());

    let unsaved = UnsavedWork::default();
    let removal = Removal::Manual {
        unsaved: &unsaved,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on: false,
    };
    manager
        .spaces
        .remove(&*manager, &SpaceSelector::id(&workspace.id), removal)
        .await
        .unwrap();
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn every_removal_mode_reverifies_ownership_after_hooks() {
    let script = r#"common=$(git rev-parse --path-format=absolute --git-common-dir)
branch=$(git symbolic-ref --short HEAD)
cd /
git --git-dir="$common" worktree remove --force "$SHOAL_WORKSPACE_PATH"
git --git-dir="$common" worktree add "$SHOAL_WORKSPACE_PATH" "$branch""#;
    for unsaved in [None, Some(UnsavedWork::default()), Some(UnsavedWork::All)] {
        let (manager, workspace) = fixture_with_removal_hook(script).await;
        let removal = match unsaved {
            None => Removal::Automatic {
                snapshot: manager
                    .spaces
                    .cleanup_snapshot(&*manager, &workspace.id)
                    .await
                    .unwrap()
                    .unwrap(),
                cause: EventCause::Idle,
            },
            Some(ref unsaved) => Removal::Manual {
                unsaved,
                inspection: InspectionPolicy::GitOnly,
                taking: None,
                for_repository: None,
                moved: None,
                lives_on: false,
            },
        };
        assert!(
            manager
                .spaces
                .remove(&*manager, &SpaceSelector::id(&workspace.id), removal)
                .await
                .is_err()
        );
        assert!(workspace.path.exists());
        assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_ok());
    }
}

#[tokio::test]
async fn removal_retains_session_logs_and_places_until_ownership_is_released() {
    let (manager, workspace) = fixture().await;
    let state = manager.paths.space_state(&workspace.id);
    fs::create_dir_all(&state).unwrap();
    let log = state.join("session.log");
    fs::write(&log, "session output").unwrap();
    fs::write(workspace.path.join("untracked"), "work to keep").unwrap();

    assert!(
        manager
            .spaces
            .remove_selected(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                UnsavedWork::default(),
                InspectionPolicy::GitOnly
            )
            .await
            .is_err()
    );
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_ok());
    assert_eq!(fs::read_to_string(&log).unwrap(), "session output");
    assert!(manager.closed_places.lock().unwrap().is_empty());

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
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_err());
    assert!(!state.exists());
    assert_eq!(*manager.closed_places.lock().unwrap(), [workspace.id]);
}

#[tokio::test]
async fn removal_needs_consent_to_delete_commits_on_a_detached_head() {
    let (manager, workspace) = fixture().await;
    git(&workspace.path, &["switch", "--detach"]);
    fs::write(workspace.path.join("detached-work"), "work to keep\n").unwrap();
    crate::stand_in::commit(&workspace.path, "detached-work");
    let head = git(&workspace.path, &["rev-parse", "HEAD"]);

    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await;
    assert!(removed.is_err());
    assert!(workspace.path.is_dir());
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_ok());
    assert_eq!(git(&workspace.path, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        fs::read_to_string(workspace.path.join("detached-work")).unwrap(),
        "work to keep\n"
    );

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
    assert!(!workspace.path.exists());
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_err());
}

#[tokio::test]
async fn consent_covers_only_the_unsaved_work_it_saw() {
    let (manager, workspace) = fixture().await;
    fs::write(workspace.path.join("draft"), "draft\n").unwrap();
    let check = manager
        .spaces
        .check_manual_removal(&*manager, &SpaceSelector::id(&workspace.id), false)
        .await
        .unwrap();
    let files_only = UnsavedWork::confirming(&check);
    git(&workspace.path, &["switch", "--detach"]);
    fs::write(workspace.path.join("later"), "later\n").unwrap();
    crate::stand_in::commit(&workspace.path, "later");

    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            files_only,
            InspectionPolicy::GitOnly,
        )
        .await;
    assert!(removed.is_err());
    assert!(workspace.path.join("draft").exists());

    let check = manager
        .spaces
        .check_manual_removal(&*manager, &SpaceSelector::id(&workspace.id), false)
        .await
        .unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::confirming(&check),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn removal_retains_hook_edits_until_confirmed_and_checkpoints_the_latest_files() {
    let (manager, workspace) =
        fixture_with_removal_hook("echo edit >> tracked\necho note >> draft").await;
    let selector = SpaceSelector::id(&workspace.id);
    let remove = async || {
        let check = manager
            .spaces
            .check_manual_removal(&*manager, &selector, true)
            .await
            .unwrap();
        let confirmed = UnsavedWork::confirming(&check);
        manager
            .spaces
            .remove_selected(&*manager, &selector, confirmed, InspectionPolicy::GitOnly)
            .await
    };

    let error = remove().await.unwrap_err().to_string();
    assert!(error.contains("during removal hooks"), "{error}");
    let read = |path| fs::read_to_string(workspace.path.join(path)).unwrap();
    assert_eq!(read("tracked"), "initial\nedit\n");
    assert_eq!(read("draft"), "note\n");

    remove().await.unwrap();
    let removed = manager.spaces.removed_space(&selector).await.unwrap();
    let checkpoint = &removed.kept_worktree().unwrap().checkpoint;
    assert!(!checkpoint.files_omitted);
    let repo = manager
        .find_repository(workspace.repository_id())
        .await
        .unwrap();
    let commit = &checkpoint.commit;
    let saved = |path: &str| git(&repo.path, &["show", &format!("{commit}:{path}")]);
    assert_eq!(saved("tracked"), "initial\nedit\nedit\n");
    assert_eq!(saved("draft"), "note\nnote\n");
}

#[tokio::test]
async fn removal_keeps_files_it_promised_to_restore_when_the_checkpoint_cannot() {
    let (manager, workspace) = fixture().await;
    fs::write(workspace.path.join("draft"), "draft\n").unwrap();
    let promised = |files_restorable| UnsavedWork::Confirmed {
        files: true,
        detached_head: None,
        files_restorable,
        children: None,
    };
    repository(&workspace.path, "nested");

    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            promised(true),
            InspectionPolicy::GitOnly,
        )
        .await;
    assert!(removed.is_err());
    assert!(workspace.path.join("draft").exists());

    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            promised(false),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn removal_of_a_detached_head_without_unpushed_commits_keeps_the_branch() {
    let (manager, workspace) = fixture().await;
    let repo = manager
        .find_repository(workspace.repository_id())
        .await
        .unwrap();
    let head = git(&workspace.path, &["rev-parse", "HEAD"]);
    git(&workspace.path, &["switch", "--detach"]);

    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!workspace.path.exists());
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_err());
    assert_eq!(
        git(&repo.path, &["rev-parse", "--verify", "refs/heads/policy"]),
        head
    );
}

#[tokio::test]
async fn directory_activity_distinguishes_inspection_from_removal_checks() {
    for (removal, scans_directory) in [
        (
            Removal::Manual {
                unsaved: &NOTHING,
                inspection: InspectionPolicy::GitOnly,
                taking: None,
                for_repository: None,
                moved: None,
                lives_on: false,
            },
            false,
        ),
        (
            Removal::Manual {
                unsaved: &NOTHING,
                inspection: InspectionPolicy::IncludeDirectoryProcesses,
                taking: None,
                for_repository: None,
                moved: None,
                lives_on: false,
            },
            true,
        ),
        (
            Removal::Automatic {
                snapshot: Snapshot {
                    rule: Rule::Idle,
                    signals: 0,
                    tree: 0,
                },
                cause: EventCause::Idle,
            },
            true,
        ),
        (Removal::Merged { head: "" }, true),
    ] {
        let (manager, workspace) = fixture().await;
        let mut child = held_child()
            .env_clear()
            .env("SHOAL_TEST_PROCESS", "1")
            .current_dir(&workspace.path)
            .spawn()
            .unwrap();
        let check = manager
            .spaces
            .check_removal(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                removal.inspection(),
            )
            .await
            .unwrap();
        assert_eq!(!check.processes.is_empty(), scans_directory);
        assert!(
            manager
                .spaces
                .cleanup_snapshot(&*manager, &workspace.id)
                .await
                .unwrap()
                .is_none()
        );
        let head = git(&workspace.path, &["rev-parse", "HEAD"]);
        let removal = match removal {
            Removal::Merged { .. } => Removal::Merged { head: head.trim() },
            other => other,
        };
        let result = manager
            .spaces
            .remove(&*manager, &SpaceSelector::id(&workspace.id), removal)
            .await;
        assert_eq!(
            result.is_err(),
            matches!(removal, Removal::Automatic { .. })
        );
        assert_held(&mut child);
        child.kill().await.unwrap();
        child.wait().await.unwrap();
    }
}

#[tokio::test]
async fn removal_stops_processes_carrying_the_workspace_identity() {
    let (manager, workspace) = fixture().await;
    let root = &manager.root;
    let mut owned = workspace_process(root.path(), workspace.id.as_str());
    let mut unrelated = workspace_process(root.path(), "another-workspace");
    let owned_identity = identity::capture(owned.id().unwrap()).unwrap().unwrap();
    let unrelated_identity = identity::capture(unrelated.id().unwrap()).unwrap().unwrap();

    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();

    assert!(!identity::alive(&owned_identity).unwrap());
    assert!(identity::alive(&unrelated_identity).unwrap());
    owned.wait().await.unwrap();
    unrelated.kill().await.unwrap();
}

#[tokio::test]
async fn removal_stops_processes_its_post_remove_hook_leaves() {
    // The hook returns once its background process has written its PID.
    let (manager, workspace) = fixture_with_hook("hooks.post_remove", |root| {
        let pid = root.join("background");
        format!(
            "python3 -c \"import os, time; os.setsid(); \
             open('{pid}.tmp', 'w').write(str(os.getpid())); \
             os.rename('{pid}.tmp', '{pid}'); time.sleep(300)\" >/dev/null 2>&1 &\n\
             while [ ! -e '{pid}' ]; do sleep 1; done",
            pid = pid.display()
        )
    })
    .await;
    let root = &manager.root;

    let outcome = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();

    assert_eq!(outcome.hook_error, None);
    let pid = fs::read_to_string(root.path().join("background")).unwrap();
    assert_eq!(identity::capture(pid.parse().unwrap()).unwrap(), None);
}

#[tokio::test]
async fn removal_deletes_a_branch_a_remote_has_and_keeps_unpushed_work() {
    let (manager, unpushed) = fixture().await;
    let root = &manager.root;
    let repo = manager
        .find_repository(unpushed.repository_id())
        .await
        .unwrap();
    let pushed = manager
        .create_workspace(&repo.id, "pushed".into(), None, None, None)
        .await
        .unwrap();
    let origin = root.path().join("origin.git");
    git(
        root.path(),
        &["init", "-q", "--bare", origin.to_str().unwrap()],
    );
    git(
        &repo.path,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&repo.path, &["push", "-q", "origin", "main"]);
    git(&repo.path, &["remote", "set-head", "origin", "main"]);
    for workspace in [&unpushed, &pushed] {
        fs::write(workspace.path.join("work"), workspace.branch_or_name()).unwrap();
        crate::stand_in::commit(&workspace.path, "work");
    }
    git(&pushed.path, &["push", "-q", "origin", "pushed"]);

    for (workspace, deleted) in [(&pushed, true), (&unpushed, false)] {
        let removed = manager
            .spaces
            .remove_selected(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                UnsavedWork::default(),
                InspectionPolicy::GitOnly,
            )
            .await
            .unwrap();
        assert_eq!(removed.branch_outcome.is_deleted(), deleted);
        let branch = git(
            &repo.path,
            &["branch", "--list", workspace.branch_or_name()],
        );
        assert_eq!(
            branch.trim().is_empty(),
            deleted,
            "{}",
            workspace.branch_or_name()
        );
    }
}

#[tokio::test]
async fn branch_removal_uses_the_inspected_default_branch() {
    let (manager, workspace) = fixture().await;
    let repo = manager
        .find_repository(workspace.repository_id())
        .await
        .unwrap();
    for (inspected_default, later_default, delete) in [
        (
            "main",
            workspace.branch().map(BranchName::as_str).unwrap(),
            true,
        ),
        (
            workspace.branch().map(BranchName::as_str).unwrap(),
            "main",
            false,
        ),
    ] {
        git(
            &repo.path,
            &[
                "symbolic-ref",
                "HEAD",
                &git::local_ref(&inspected_default.into()),
            ],
        );
        let check = manager
            .spaces
            .check_removal(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                InspectionPolicy::GitOnly,
            )
            .await
            .unwrap();
        assert_eq!(check.default_branch.as_deref(), Some(inspected_default));
        assert!(check.branch_preserved());
        git(
            &repo.path,
            &[
                "symbolic-ref",
                "HEAD",
                &git::local_ref(&later_default.into()),
            ],
        );

        let (_, branch) = removal_options(&check, Removal::Deleted, false);
        assert_eq!(matches!(branch, BranchRemoval::Delete), delete);
    }
}

#[tokio::test]
async fn automatic_removal_keeps_branch_when_default_branch_is_unknown() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let origin = root.path().join("origin.git");
    git(
        &path,
        &[
            "clone",
            "--bare",
            path.to_str().unwrap(),
            origin.to_str().unwrap(),
        ],
    );
    git(
        &path,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&path, &["fetch", "origin"]);
    git(&path, &["branch", "--set-upstream-to=origin/main", "main"]);
    // Model a remote without origin/HEAD, which fetch may have recorded.
    git(&path, &["remote", "set-head", "origin", "-d"]);
    git(&path, &["switch", "-c", "other"]);
    let worktree = root.path().join("main-worktree");
    git(
        &path,
        &["worktree", "add", worktree.to_str().unwrap(), "main"],
    );
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager.adopt(&repo.id, &worktree).await.unwrap();
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(removed.removed);
    assert!(!worktree.exists());
    assert!(!git(&path, &["rev-parse", "--verify", "refs/heads/main"]).is_empty());
}

#[tokio::test]
async fn removal_stops_detached_processes_running_from_the_worktree() {
    let (manager, workspace) = fixture().await;
    let root = &manager.root;
    let detached =
        crate::stand_in::Detached::start(&workspace.path, &root.path().join("pids")).await;
    let mut attached = crate::stand_in::isolated_command("cat", &workspace.path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let attached_identity = identity::capture(attached.id().unwrap()).unwrap().unwrap();

    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();

    assert!(!identity::alive(&detached.shell).unwrap());
    assert!(!identity::alive(&detached.child).unwrap());
    assert_held(&mut attached);
    assert!(identity::alive(&attached_identity).unwrap());
    attached.kill().await.unwrap();
}

#[tokio::test]
async fn removal_stops_detached_programs_built_in_the_worktree() {
    let (manager, workspace) = fixture().await;
    let root = &manager.root;
    let built = build_program(&workspace);
    let elsewhere = root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let detached = crate::stand_in::Adopted::start(
        &elsewhere,
        &crate::stand_in::runs_until_stopped(&built),
        &[],
        &root.path().join("pid"),
    )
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

    assert!(!identity::alive(&detached.identity).unwrap());
}

#[tokio::test]
async fn automatic_removal_stops_detached_programs_built_in_the_worktree() {
    let (manager, workspace) = fixture().await;
    let root = &manager.root;
    let built = build_program(&workspace);
    let elsewhere = root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let detached = crate::stand_in::Adopted::start(
        &elsewhere,
        &crate::stand_in::runs_until_stopped(&built),
        &[],
        &root.path().join("pid"),
    )
    .await;
    let snapshot = manager
        .spaces
        .cleanup_snapshot(&*manager, &workspace.id)
        .await
        .unwrap()
        .unwrap();

    manager
        .spaces
        .remove_idle(&*manager, &SpaceSelector::id(&workspace.id), snapshot)
        .await
        .unwrap();

    assert!(!workspace.path.exists());
    assert!(!identity::alive(&detached.identity).unwrap());
}

#[tokio::test]
async fn removal_leaves_detached_processes_in_a_replaced_worktree_alone() {
    let (manager, workspace) = fixture_with_hook("hooks.pre_remove", |root| {
        format!(
            r#"common=$(git rev-parse --path-format=absolute --git-common-dir)
branch=$(git symbolic-ref --short HEAD)
cd /
git --git-dir="$common" worktree remove --force "$SHOAL_WORKSPACE_PATH"
git --git-dir="$common" worktree add "$SHOAL_WORKSPACE_PATH" "$branch"
cd "$SHOAL_WORKSPACE_PATH"
env -i PATH="$PATH" sh -c 'sleep 300 & echo $$ $! > {pids}.tmp; mv {pids}.tmp {pids}; wait' >/dev/null 2>&1 &
while [ ! -e '{pids}' ]; do sleep 1; done"#,
            pids = root.join("pids").display()
        )
    })
    .await;
    let root = &manager.root;

    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await;

    let detached = crate::stand_in::Detached::recorded(&root.path().join("pids")).await;
    assert!(removed.is_err());
    assert!(identity::alive(&detached.shell).unwrap());
    assert!(identity::alive(&detached.child).unwrap());
}

#[tokio::test]
async fn a_removal_moves_results_up_in_the_transaction_that_deletes_it() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let top = manager
        .create_workspace(&repo.id, "top".into(), None, None, None)
        .await
        .unwrap();
    let middle = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&top.id),
            "middle".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let bottom = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&middle.id),
            "bottom".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let report = temp.path().join("report.md");
    fs::write(&report, "No leaks").unwrap();
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&bottom.id),
            Done {
                results: vec![report.into()],
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&bottom.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let removing = crate::state::WorkspaceState::Removing;
    (manager.spaces)
        .set_state(&middle.id, removing, None)
        .await
        .unwrap();
    manager
        .spaces
        .delete_space_record(
            &*manager,
            &crate::model::Space::from(middle.clone()),
            EventCause::Manual,
            true,
        )
        .await
        .unwrap();
    let state = manager.store.state();
    let files = shoal_store::space_files::files_of(&state, &bottom.id);
    let parent = files.first().map(|file| &file.parent_id);
    assert_eq!(parent, Some(&top.id));
}

#[tokio::test]
async fn a_clean_confirmation_naming_children_removes_clean_only() {
    let (manager, workspace) = fixture().await;
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let check = manager
        .spaces
        .check_manual_removal(&*manager, &SpaceSelector::id(&workspace.id), false)
        .await
        .unwrap();
    let confirmed = UnsavedWork::confirming(&check);
    assert_eq!(confirmed.children(), Some(&[child.id][..]));
    let check = crate::removal::Inspection {
        check: check.worktree.unwrap(),
        default_branch: None,
        idle_restores: vec![],
    };
    let manual = |unsaved| Removal::Manual {
        unsaved,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on: false,
    };
    let (files, _) = removal_options(&check, manual(&confirmed), false);
    assert!(matches!(files, FileRemoval::CleanOnly));
    let (files, _) = removal_options(&check, manual(&UnsavedWork::All), false);
    assert!(matches!(files, FileRemoval::Force));
}

#[tokio::test]
async fn idle_cleanup_takes_a_disposable_workspace_whatever_it_holds() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let new = |disposable| crate::workspace::NewWorkspace {
        options: crate::protocol::CreationOptions {
            disposable,
            ..Default::default()
        },
        ..Default::default()
    };
    let disposable = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "scratch".into(), None, new(true))
        .await
        .unwrap();
    let kept = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "kept".into(), None, new(false))
        .await
        .unwrap();
    for workspace in [&disposable, &kept] {
        fs::write(workspace.path.join("draft"), "unsaved").unwrap();
    }
    assert!(matches!(
        manager
            .spaces
            .cleanup_reason(&*manager, &crate::model::Space::from(disposable.clone()))
            .await,
        CleanupReason::Idle { .. }
    ));
    assert!(!matches!(
        manager
            .spaces
            .cleanup_reason(&*manager, &crate::model::Space::from(kept.clone()))
            .await,
        CleanupReason::Idle { .. }
    ));
}

#[tokio::test]
async fn a_disposable_workspace_deletes_only_its_own_new_branch() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    git(&path, &["branch", "kept"]);
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let disposable = || crate::workspace::NewWorkspace {
        options: crate::protocol::CreationOptions {
            disposable: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let existing = manager
        .spaces
        .open_branch_with(&*manager, &repo.id, "kept", None, disposable())
        .await;
    assert!(existing.is_err());

    let workspace = manager
        .spaces
        .create_workspace_with(&*manager, &repo.id, "scratch".into(), None, disposable())
        .await
        .unwrap();
    git(&workspace.path, &["switch", "-q", "kept"]);
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!removed.branch_outcome.is_deleted(), "{removed:?}");
    assert!(!git(&path, &["branch", "--list", "kept"]).is_empty());
    assert!(
        manager
            .spaces
            .list_kept_branches(&*manager, None)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn the_log_shows_a_removal_that_failed_once_however_often_it_fails() {
    let (manager, workspace) = fixture_with_removal_hook("exit 1").await;
    let selector = SpaceSelector::id(&workspace.id);
    for _ in 0..2 {
        manager
            .spaces
            .remove_selected(
                &*manager,
                &selector,
                NOTHING.clone(),
                InspectionPolicy::GitOnly,
            )
            .await
            .unwrap_err();
    }
    assert_eq!(
        removal_entries(&manager, &selector).await,
        [
            (EventKind::RemovalStarted, Some(EventCause::Manual)),
            (EventKind::Retained, Some(EventCause::Manual)),
        ]
    );
}

#[tokio::test]
async fn removal_forgets_a_deleted_disposable_worktree_git_still_lists() {
    let (manager, workspace) = workspace_of_kind(true).await;
    fs::remove_dir_all(&workspace.path).unwrap();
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
    assert!(
        manager
            .spaces
            .find_space(&workspace.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn removal_deletes_a_disposable_worktree_git_disowned() {
    let (manager, workspace) = disowned_workspace(true).await;
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!workspace.path.exists());
    assert!(
        manager
            .spaces
            .find_space(&workspace.id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(!removed.branch_outcome.is_deleted(), "{removed:?}");
}

#[tokio::test]
async fn removal_checkpoints_what_is_left_of_a_kept_worktree_git_disowned() {
    let (manager, workspace) = disowned_workspace(false).await;
    remove_kept_leftover(&manager, &workspace).await;
}

#[tokio::test]
async fn a_checkpoint_of_a_worktree_git_disowned_keeps_the_files_beside_a_large_one() {
    let (manager, workspace) = disowned_workspace(false).await;
    fs::write(workspace.path.join("notes.md"), "notes\n").unwrap();
    let large = fs::File::create(workspace.path.join("dump.bin")).unwrap();
    large
        .set_len(shoal_protocol::edits::MAX_SNAPSHOT_FILE_BYTES + 1)
        .unwrap();

    let removal = crate::model::CheckpointCause::Removal;
    let checkpoint = (manager.spaces)
        .checkpoint(&*manager, &workspace, removal, None)
        .await
        .unwrap();

    assert!(checkpoint.files_omitted);
    let repo = manager
        .find_repository(workspace.repository_id())
        .await
        .unwrap();
    let commit = checkpoint.commit.as_str();
    let kept = git(&repo.path, &["show", &format!("{commit}:notes.md")]);
    assert_eq!(kept, "notes\n");
}

#[tokio::test]
async fn removal_checkpoints_what_is_left_of_a_kept_worktree_without_its_link() {
    let (manager, workspace) = disowned_workspace(false).await;
    manager
        .spaces
        .record_removal_directory(&workspace)
        .await
        .unwrap();
    fs::remove_file(workspace.path.join(".git")).unwrap();
    remove_kept_leftover(&manager, &workspace).await;
}

#[tokio::test]
async fn removal_finishes_one_that_stopped_partway() {
    let (manager, workspace) = fixture().await;
    let admin_dir = cut_short_removal(&manager, &workspace, Some(DAEMON_STOPPED)).await;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            NOTHING.clone(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!workspace.path.exists());
    assert!(!admin_dir.exists());
}

#[tokio::test]
async fn a_failed_retry_keeps_the_stopped_removal_pending() {
    let (manager, workspace) = fixture().await;
    let admin_dir = cut_short_removal(&manager, &workspace, Some(DAEMON_STOPPED)).await;
    fs::write(admin_dir.join("shoal-workspace"), "another\n").unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces.remove_selected(
        &*manager,
        &selector,
        NOTHING.clone(),
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap_err();
    let retained = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(retained.state, WorkspaceState::Failed);
    let error = retained.repository.worktree.error.unwrap_or_default();
    assert!(error.starts_with(STOPPED_REMOVAL), "{error}");
    assert!(admin_dir.join("shoal-removal").exists());
}

#[tokio::test]
async fn the_check_of_a_removal_that_stopped_partway_finds_nothing_unsaved() {
    let (manager, workspace) = fixture().await;
    cut_short_removal(&manager, &workspace, Some(DAEMON_STOPPED)).await;
    let selector = SpaceSelector::id(&workspace.id);
    let check = (manager.spaces)
        .check_manual_removal(&*manager, &selector, true)
        .await
        .unwrap();
    let worktree = check.worktree.unwrap();
    assert!(!worktree.dirty, "{:?}", worktree.changed_files);
    assert!(workspace.path.join("tracked").exists());
}

#[tokio::test]
async fn removal_takes_a_worktree_that_lost_its_git_link() {
    let (manager, workspace) = fixture().await;
    fs::remove_file(workspace.path.join(".git")).unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let check = (manager.spaces)
        .check_manual_removal(&*manager, &selector, true)
        .await
        .unwrap();
    assert!(!check.worktree.unwrap().dirty);
    (manager.spaces)
        .remove_selected(
            &*manager,
            &selector,
            NOTHING.clone(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn a_readied_workspace_keeps_its_deletions() {
    check_deletions_kept(None).await;
}

#[tokio::test]
async fn a_workspace_failed_otherwise_keeps_its_deletions() {
    check_deletions_kept(Some("setup failed")).await;
}

#[tokio::test]
async fn startup_restores_what_a_cut_short_removal_deleted() {
    let (manager, workspace) = fixture().await;
    let admin_dir = cut_short_removal(&manager, &workspace, Some(DAEMON_STOPPED)).await;
    manager.spaces.restore_interrupted_removals().await.unwrap();
    assert_eq!(git(&workspace.path, &["status", "--porcelain"]), "");
    assert!(!admin_dir.join("shoal-removal").exists());
}

#[tokio::test]
#[ignore = "helper the runner repository test starts"]
async fn workspace_life_with_git_in_a_hook() {
    let (manager, workspace) = fixture_with_removal_hook("git branch hooked").await;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
}

/// A Git hook or `git rebase --exec` running the tests exports `GIT_DIR` and
/// its relatives, which neither the daemon's Git nor what it starts follows.
#[test]
fn a_runners_repository_variables_reach_no_git_of_the_tests() {
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let runner = repository(root.path(), "runner");
    let git_dir = runner.join(".git");
    let state = || {
        [
            &["for-each-ref"][..],
            &["worktree", "list", "--porcelain"],
            &["ls-files", "--stage"],
            &["config", "--local", "--list"],
        ]
        .map(|args| git(&runner, args))
    };
    let before = state();
    let program = std::env::current_exe().unwrap();
    let output = shoal_core::test_support::unmarked(program.to_str().unwrap())
        .args([
            "--exact",
            "lifecycle::tests::workspace_life_with_git_in_a_hook",
            "--ignored",
        ])
        .env("GIT_DIR", &git_dir)
        .env("GIT_WORK_TREE", &runner)
        .env("GIT_INDEX_FILE", git_dir.join("index"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(state(), before);
}

#[tokio::test]
async fn removal_deletes_what_a_failed_checkout_left() {
    let (manager, workspace) = failed_checkout().await;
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
    assert!(!workspace.path.exists());
    assert!(
        manager
            .spaces
            .find_space(&workspace.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn removal_retains_a_failed_checkouts_directory_without_its_git_link() {
    let (manager, workspace) = failed_checkout().await;
    fs::remove_file(workspace.path.join(".git")).unwrap();
    retains_unproven(&manager, &workspace).await;
}

#[tokio::test]
async fn removal_retains_a_failed_checkouts_directory_linked_to_another_repository() {
    let (manager, workspace) = failed_checkout().await;
    let root = &manager.root;
    let other = repository(root.path(), "other");
    let admin_dir = other.join(".git/worktrees/scratch");
    fs::write(
        workspace.path.join(".git"),
        format!("gitdir: {}\n", admin_dir.display()),
    )
    .unwrap();
    retains_unproven(&manager, &workspace).await;
}

#[test]
fn removals_below_elsewhere_keep_the_cause_of_the_removal_they_are_part_of() {
    let cause = |removal: Removal<'_>| removal.below_elsewhere().unwrap().cause;
    let idle_child = Removal::Parent {
        cause: EventCause::Idle,
        confirmed: None,
        moved: None,
        lives_on: false,
        handovers: crate::stops::HandoverHold::Free,
        announced: true,
        deletes_all_unsaved: false,
    };
    assert_eq!(cause(idle_child), EventCause::Idle);
    assert_eq!(cause(idle_child.of_child()), EventCause::Idle);
    let asked = Removal::Manual {
        unsaved: &UnsavedWork::All,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on: false,
    };
    assert_eq!(cause(asked.of_child()), EventCause::Manual);
}

#[test]
fn a_space_that_lives_on_elsewhere_ends_here_only_with_the_spaces_it_takes() {
    let ending = |lives_on| Removal::Manual {
        unsaved: &UnsavedWork::All,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on,
    };
    let (moved, removed) = (ending(true), ending(false));
    assert!(!moved.ends_space());
    assert!(!moved.of_child().ends_space());
    assert!(removed.ends_space());
    assert!(removed.of_child().ends_space());
}

fn manual(unsaved: &UnsavedWork, lives_on: bool) -> Removal<'_> {
    Removal::Manual {
        unsaved,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on,
    }
}

#[tokio::test]
async fn removing_the_worker_of_a_worktree_another_space_holds_keeps_it_for_that_space() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    let unsaved = UnsavedWork::default();
    let selector = SpaceSelector::id(&workspace.id);

    (manager.spaces)
        .remove(&*manager, &selector, manual(&unsaved, false))
        .await
        .unwrap();

    assert!(workspace.path.exists());
    let worktree = &workspace.repository.worktree.id;
    let state = manager.store.state();
    let accessors = crate::accesses::records::accessors(&state, worktree);
    let spaces: Vec<_> = accessors.iter().map(|access| &access.space).collect();
    assert_eq!(spaces, [&keeper.id]);
    let removed = manager.spaces.removed_space(&selector).await.unwrap();
    assert_eq!(removed.worked_in.as_ref(), Some(worktree), "{removed:?}");
    assert!(removed.worktree.is_none(), "{removed:?}");
}

#[tokio::test]
async fn a_worker_s_removal_holds_the_worktree_that_stays_until_it_ends() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    let unsaved = UnsavedWork::default();
    let worktree = workspace.repository.worktree.id.clone();
    let state = |manager: &Fixture| {
        let state = manager.store.state();
        shoal_store::spaces::worktree_row(&state, &worktree).map(|row| row.state)
    };

    let reserved = (manager.spaces)
        .reserve_space(&*manager, &workspace.id, manual(&unsaved, false))
        .await
        .unwrap();
    assert_eq!(state(&manager), Some(WorkspaceState::Stopping));
    let error = anyhow::anyhow!("stopped");
    let cause = crate::model::EventCause::Manual;
    (manager.spaces)
        .release_space(reserved, false, &[], cause, &error)
        .await
        .unwrap();
    assert_eq!(state(&manager), Some(WorkspaceState::Ready));
}

/// Leaves `workspace` in `state` with `error`, its worktree held by another
/// space too.
async fn share_worktree(
    manager: &Fixture,
    workspace: &Workspace,
    (state, error): (WorkspaceState, Option<String>),
) {
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(manager, &keeper.id, workspace).await;
    (manager.spaces)
        .set_state(&workspace.id, state, error)
        .await
        .unwrap();
}

fn settled_states() -> [(WorkspaceState, Option<String>); 2] {
    [
        (WorkspaceState::Ready, None),
        (WorkspaceState::Failed, Some("setup exited 1".into())),
    ]
}

fn state_and_error(
    manager: &Fixture,
    worktree: &shoal_ids::worktree_ids::WorktreeId,
) -> (WorkspaceState, Option<String>) {
    let state = manager.store.state();
    let row = shoal_store::spaces::worktree_row(&state, worktree).unwrap();
    (row.state, row.record.error.clone())
}

#[tokio::test]
async fn a_worktree_another_space_keeps_returns_to_its_state_once_a_daemon_restarts() {
    for before in settled_states() {
        let (manager, workspace) = fixture_supplying(|daemon| {
            daemon.alone();
            let recorded = daemon.recorded.clone();
            daemon.execution_records =
                Box::new(crate::stand_in::execution_records::Uninterrupted(recorded));
            daemon.lease_records = Box::new(crate::stand_in::lease_records::Unleased);
        })
        .await;
        share_worktree(&manager, &workspace, before.clone()).await;
        let worktree = workspace.repository.worktree.id.clone();
        let unsaved = UnsavedWork::default();
        let _reserved = (manager.spaces)
            .reserve_space(&*manager, &workspace.id, manual(&unsaved, false))
            .await
            .unwrap();
        assert_eq!(
            state_and_error(&manager, &worktree).0,
            WorkspaceState::Stopping
        );

        manager.spaces.interrupted_operations().await.unwrap();

        assert_eq!(state_and_error(&manager, &worktree), before);
    }
}

#[tokio::test]
async fn a_worktree_another_space_keeps_returns_to_its_state_once_the_removal_ends_early() {
    for before in settled_states() {
        let (manager, workspace) = workspace_of_kind(false).await;
        share_worktree(&manager, &workspace, before.clone()).await;
        let worktree = workspace.repository.worktree.id.clone();
        let unsaved = UnsavedWork::default();
        let reserved = (manager.spaces)
            .reserve_space(&*manager, &workspace.id, manual(&unsaved, false))
            .await
            .unwrap();
        assert_eq!(
            state_and_error(&manager, &worktree).0,
            WorkspaceState::Stopping
        );

        drop(reserved);

        let ended = (manager.spaces).await_reservation_end(&worktree, || Ok(()));
        shoal_core::test_support::stalls::guard("the reservation's end", ended)
            .await
            .unwrap();
        assert_eq!(state_and_error(&manager, &worktree), before);
    }
}

#[tokio::test]
async fn the_record_of_a_worker_whose_worktree_stayed_does_not_leave_the_machine() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    let unsaved = UnsavedWork::default();
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .remove(&*manager, &selector, manual(&unsaved, false))
        .await
        .unwrap();

    let file = manager.root.path().join("exported");
    let carrying = shoal_protocol::transfer::Carrying::Subtree;
    let refused = (manager.spaces)
        .export_removed_space(&*manager, &selector, file, &carrying)
        .await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("stayed on this machine"), "{error}");
}

#[tokio::test]
async fn the_last_holder_takes_a_worktree_whose_worker_went_and_its_restore_gives_it_back() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    let labels = shoal_protocol::labels::Labels::from(["benchmark".into()]);
    manager
        .spaces
        .edit_worktree_labels(
            workspace.repository.worktree.id.clone(),
            shoal_protocol::labels::Change {
                add: labels.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    fs::write(workspace.path.join("unsaved.txt"), "kept").unwrap();
    let unsaved = UnsavedWork::default();
    (manager.spaces)
        .remove(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            manual(&unsaved, false),
        )
        .await
        .unwrap();
    let worktree = workspace.repository.worktree.id.clone();
    let keeper_selector = SpaceSelector::id(&keeper.id);

    (manager.spaces)
        .remove(&*manager, &keeper_selector, manual(&unsaved, false))
        .await
        .unwrap();

    assert!(!workspace.path.exists());
    let state = manager.store.state();
    assert!(shoal_store::spaces::worktree_row(&state, &worktree).is_none());
    let removed = manager
        .spaces
        .removed_space(&keeper_selector)
        .await
        .unwrap();
    assert_eq!(removed.held_worktrees, std::slice::from_ref(&worktree));
    let kept =
        crate::worktree_removals::records::read(&state, &worktree).expect("a record keeps it");
    let accesses: Vec<_> = (kept.accesses.iter())
        .map(|access| (&access.space_id, access.hold.is_some()))
        .collect();
    assert_eq!(accesses, [(&keeper.id, true)]);
    let file = manager.root.path().join("exported");
    let carrying = shoal_protocol::transfer::Carrying::Subtree;
    let exported = (manager.spaces)
        .export_removed_space(&*manager, &keeper_selector, file, &carrying)
        .await;
    let error = format!("{:#}", exported.unwrap_err());
    assert!(error.contains("keeps worktrees it held"), "{error}");

    (manager.spaces)
        .restore_space(
            &*manager,
            &keeper_selector,
            None,
            crate::scope::Caller::root(),
        )
        .await
        .unwrap();

    let state = manager.store.state();
    let row = shoal_store::spaces::worktree_row(&state, &worktree).expect("the worktree came back");
    assert_eq!(row.record.labels, labels);
    assert!(row.path.join("unsaved.txt").exists());
    assert_eq!(
        shoal_store::spaces::working_in(&state, &worktree).count(),
        0
    );
    let accesses = crate::accesses::records::accessors(&state, &worktree);
    assert!(
        matches!(accesses.as_slice(), [access] if access.space == keeper.id && access.hold),
        "{accesses:?}"
    );
    assert!(crate::restore::records::stored(&state, &keeper.id).is_none());
    assert!(crate::worktree_removals::records::read(&state, &worktree).is_none());
}

async fn worker_gone_with_readers() -> (Fixture, Workspace, Workspace, Workspace) {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    let reader = manager
        .create_workspace(workspace.repository_id(), "reader".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    let worktree = workspace.repository.worktree.id.clone();
    let (space, read) = (reader.id.clone(), worktree.clone());
    (manager.store)
        .write(move |tx| {
            let access = crate::model::Access::Read;
            crate::accesses::records::grant(tx, &space, &read, access, None);
            Ok(())
        })
        .await
        .unwrap();
    let unsaved = UnsavedWork::default();
    (manager.spaces)
        .remove(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            manual(&unsaved, false),
        )
        .await
        .unwrap();
    fs::write(workspace.path.join("unsaved.txt"), "kept").unwrap();
    (manager, workspace, keeper, reader)
}

#[tokio::test]
async fn removing_a_worktree_for_every_space_ends_each_access_and_keeps_a_record() {
    let (manager, workspace, keeper, reader) = worker_gone_with_readers().await;
    let worktree = workspace.repository.worktree.id.clone();

    (manager.spaces)
        .remove_unworked_worktree(&*manager, &worktree, Some(&keeper.id))
        .await
        .unwrap();

    assert!(!workspace.path.exists());
    git(
        &keeper.path,
        &["rev-parse", "--verify", "refs/heads/scratch"],
    );
    let state = manager.store.state();
    assert!(shoal_store::spaces::worktree_row(&state, &worktree).is_none());
    let accesses = crate::accesses::records::accessors(&state, &worktree);
    assert!(accesses.is_empty(), "{accesses:?}");
    let removed =
        crate::worktree_removals::records::read(&state, &worktree).expect("a record keeps it");
    let mut kept: Vec<_> = (removed.accesses.iter())
        .map(|access| (&access.space_id, access.hold.is_some()))
        .collect();
    kept.sort();
    let mut expected = [(&keeper.id, true), (&reader.id, false)];
    expected.sort();
    assert_eq!(kept, expected);
    assert_eq!(removed.worker, None);
    let checkpoint = (manager.spaces)
        .numbered_checkpoint(&workspace, removed.checkpoint)
        .await
        .unwrap();
    assert!(!checkpoint.files_omitted);
}

#[tokio::test]
async fn removing_a_worktree_for_every_space_leaves_the_acting_space_s_processes() {
    let (manager, workspace, keeper, _) = worker_gone_with_readers().await;
    let worktree = workspace.repository.worktree.id.clone();
    let mut kept = workspace_process(manager.root.path(), keeper.id.as_str());
    let identity = identity::capture(kept.id().unwrap()).unwrap().unwrap();

    (manager.spaces)
        .remove_unworked_worktree(&*manager, &worktree, Some(&keeper.id))
        .await
        .unwrap();

    assert!(identity::alive(&identity).unwrap());
    kept.kill().await.unwrap();
}

#[tokio::test]
async fn removing_a_worktree_for_every_space_refuses_one_another_builds_on() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    let selector = SpaceSelector::id(&keeper.id);
    (manager.spaces)
        .set_base_workspace(&*manager, &selector, Some(workspace.id.to_string()))
        .await
        .unwrap();
    let unsaved = UnsavedWork::default();
    (manager.spaces)
        .remove(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            manual(&unsaved, false),
        )
        .await
        .unwrap();

    let worktree = workspace.repository.worktree.id.clone();
    let refused = (manager.spaces)
        .remove_unworked_worktree(&*manager, &worktree, Some(&keeper.id))
        .await
        .unwrap_err();

    assert!(
        format!("{refused:#}").contains("builds on its branch"),
        "{refused:#}"
    );
    assert!(workspace.path.exists());
}

#[tokio::test]
async fn restoring_a_worktree_no_removal_took_is_refused() {
    let (manager, workspace) = fixture().await;
    let number = workspace.repository.worktree.number;

    let selector = shoal_protocol::model::WorktreeSelector::Number(number);
    let refused = (manager.spaces)
        .restore_worktree(&*manager, &selector, Some(&workspace.id))
        .await
        .unwrap_err();

    assert!(
        format!("{refused:#}").contains("was not removed"),
        "{refused:#}"
    );
}

#[tokio::test]
async fn restoring_a_worktree_still_here_is_refused() {
    let (manager, workspace, keeper, _) = worker_gone_with_readers().await;
    let cause = crate::model::CheckpointCause::Removal;
    let checkpoint = (manager.spaces)
        .checkpoint(&*manager, &workspace, cause, None)
        .await
        .unwrap();
    let kept = *crate::restore::records::kept_worktree(
        &manager.store.state(),
        &workspace.repository.worktree,
        checkpoint,
    )
    .unwrap();
    (manager.store)
        .write(move |tx| {
            crate::worktree_removals::records::keep(tx, &kept, None);
            Ok(())
        })
        .await
        .unwrap();

    let selector = shoal_protocol::model::WorktreeSelector::Id(workspace.repository.worktree.id);
    let refused = (manager.spaces)
        .restore_worktree(&*manager, &selector, Some(&keeper.id))
        .await
        .unwrap_err();

    assert!(format!("{refused:#}").contains("still here"), "{refused:#}");
}

#[tokio::test]
async fn restoring_a_removed_worktree_gives_each_space_its_access_back() {
    let (manager, workspace, keeper, reader) = worker_gone_with_readers().await;
    let worktree = workspace.repository.worktree.id.clone();
    let number = workspace.repository.worktree.number;
    (manager.spaces)
        .remove_unworked_worktree(&*manager, &worktree, Some(&keeper.id))
        .await
        .unwrap();

    let selector = shoal_protocol::model::WorktreeSelector::Number(number);
    let restored = (manager.spaces)
        .restore_worktree(&*manager, &selector, Some(&reader.id))
        .await
        .unwrap();

    assert_eq!(
        (&restored.worktree.id, restored.worktree.number),
        (&worktree, number)
    );
    let unsaved = fs::read_to_string(restored.worktree.path.join("unsaved.txt")).unwrap();
    assert_eq!(unsaved, "kept");
    let state = manager.store.state();
    let mut accesses: Vec<_> = (crate::accesses::records::accessors(&state, &worktree))
        .into_iter()
        .map(|access| (access.space, access.access, access.hold))
        .collect();
    accesses.sort_by(|a, b| a.0.cmp(&b.0));
    let read = crate::model::Access::Read;
    let mut expected = [
        (keeper.id.clone(), read, true),
        (reader.id.clone(), read, false),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(accesses, expected);
    assert!(crate::worktree_removals::records::read(&state, &worktree).is_none());
}

#[tokio::test]
async fn a_disposable_holder_keeps_the_work_of_a_worktree_it_takes() {
    let (manager, holder) = workspace_of_kind(true).await;
    let worker = manager
        .create_workspace(holder.repository_id(), "worker".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &holder.id, &worker).await;
    fs::write(worker.path.join("unsaved.txt"), "kept").unwrap();
    let unsaved = UnsavedWork::default();
    for id in [&worker.id, &holder.id] {
        (manager.spaces)
            .remove(&*manager, &SpaceSelector::id(id), manual(&unsaved, false))
            .await
            .unwrap();
    }

    let state = manager.store.state();
    let worktree = &worker.repository.worktree.id;
    let named = crate::restore::records::stored(&state, &holder.id).expect("a record names it");
    assert_eq!(named.held_worktrees, std::slice::from_ref(worktree));
    let kept =
        crate::worktree_removals::records::read(&state, worktree).expect("a record keeps it");
    let checkpoint = crate::workspace::checkpoints::rows::get(&state, worktree, kept.checkpoint)
        .expect("its checkpoint stays");
    assert!(!checkpoint.files_omitted);
}

#[tokio::test]
async fn a_disposable_holder_keeps_a_worktree_whose_files_a_checkpoint_cannot_keep() {
    let (manager, holder) = workspace_of_kind(true).await;
    let worker = manager
        .create_workspace(holder.repository_id(), "worker".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &holder.id, &worker).await;
    let nested = worker.path.join("nested");
    git(&worker.path, &["init", "-q", nested.to_str().unwrap()]);
    let unsaved = UnsavedWork::default();
    (manager.spaces)
        .remove(
            &*manager,
            &SpaceSelector::id(&worker.id),
            manual(&unsaved, false),
        )
        .await
        .unwrap();

    let refused = (manager.spaces)
        .remove(
            &*manager,
            &SpaceSelector::id(&holder.id),
            manual(&unsaved, false),
        )
        .await;

    assert!(refused.is_err(), "the holder went");
    assert!(nested.exists());
    let state = manager.store.state();
    let worktree = &worker.repository.worktree.id;
    assert!(crate::worktree_removals::records::read(&state, worktree).is_none());
}

#[tokio::test]
async fn a_held_worktree_that_does_not_open_again_keeps_its_record() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    let unsaved = UnsavedWork::default();
    let remove = |id: &shoal_ids::space_ids::SpaceId| {
        let selector = SpaceSelector::id(id);
        let manager = &manager;
        let unsaved = &unsaved;
        async move {
            (manager.spaces)
                .remove(&**manager, &selector, manual(unsaved, false))
                .await
                .unwrap();
        }
    };
    remove(&workspace.id).await;
    remove(&keeper.id).await;
    let checkout = manager.root.path().join("repo");
    let branch = workspace.branch().unwrap().as_str();
    let switched = std::process::Command::new("git")
        .arg("-C")
        .arg(&checkout)
        .args(["switch", "-q", "-C", branch])
        .status()
        .unwrap();
    assert!(switched.success());

    let restored = (manager.spaces)
        .restore_space(
            &*manager,
            &SpaceSelector::id(&keeper.id),
            None,
            crate::scope::Caller::root(),
        )
        .await
        .unwrap();

    let warnings = restored.warnings.join("\n");
    assert!(warnings.contains("shoal restore w"), "{warnings}");
    let state = manager.store.state();
    let worktree = &workspace.repository.worktree.id;
    assert!(crate::restore::records::stored(&state, &keeper.id).is_none());
    assert!(crate::worktree_removals::records::read(&state, worktree).is_some());
}

async fn worker_gone_from_held_worktree() -> (Fixture, Workspace, Workspace) {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    let unsaved = UnsavedWork::default();
    (manager.spaces)
        .remove(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            manual(&unsaved, false),
        )
        .await
        .unwrap();
    (manager, workspace, keeper)
}

#[tokio::test]
async fn a_worker_s_restore_refuses_the_worktree_its_last_holder_removes() {
    let (manager, workspace, keeper) = worker_gone_from_held_worktree().await;
    let worktree = workspace.repository.worktree.id.clone();
    let unsaved = UnsavedWork::default();
    let held = (manager.spaces)
        .reserve_held_worktrees(
            &*manager,
            &keeper.id,
            std::slice::from_ref(&worktree),
            manual(&unsaved, false),
        )
        .await
        .unwrap();

    let selector = SpaceSelector::id(&workspace.id);
    let restored = (manager.spaces)
        .restore_space(&*manager, &selector, None, crate::scope::Caller::root())
        .await;

    let error = format!("{:#}", restored.unwrap_err());
    assert!(error.contains("being removed"), "{error}");
    (manager.spaces).release_held_worktrees(held).await.unwrap();
}

#[tokio::test]
async fn a_last_holder_s_removal_refuses_a_worktree_whose_worker_came_back() {
    let (manager, workspace, keeper) = worker_gone_from_held_worktree().await;
    let worktree = workspace.repository.worktree.id.clone();
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .restore_space(&*manager, &selector, None, crate::scope::Caller::root())
        .await
        .unwrap();
    let unsaved = UnsavedWork::default();

    let held = (manager.spaces)
        .reserve_held_worktrees(
            &*manager,
            &keeper.id,
            std::slice::from_ref(&worktree),
            manual(&unsaved, false),
        )
        .await;

    let error = format!("{:#}", held.err().expect("the reservation is refused"));
    assert!(error.contains("again since its restore"), "{error}");
    let state = manager.store.state();
    let row = shoal_store::spaces::worktree_row(&state, &worktree).unwrap();
    assert_eq!(row.state, WorkspaceState::Ready);
}

#[tokio::test]
async fn a_restored_worker_works_again_in_the_worktree_that_stayed() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    let unsaved = UnsavedWork::default();
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .remove(&*manager, &selector, manual(&unsaved, false))
        .await
        .unwrap();

    (manager.spaces)
        .restore_space(&*manager, &selector, None, crate::scope::Caller::root())
        .await
        .unwrap();

    let worktree = &workspace.repository.worktree.id;
    let state = manager.store.state();
    assert_eq!(
        shoal_store::spaces::worktree_of(&state, &workspace.id).as_ref(),
        Some(worktree)
    );
    let accesses = crate::accesses::records::accessors(&state, worktree);
    let restored = accesses.iter().find(|access| access.space == workspace.id);
    assert!(
        restored.is_some_and(|access| access.hold && access.access == crate::model::Access::Write),
        "{accesses:?}"
    );
}

#[tokio::test]
async fn moving_away_the_worker_of_a_worktree_another_space_holds_is_refused() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &keeper.id, &workspace).await;
    let unsaved = UnsavedWork::default();

    let refused = (manager.spaces)
        .remove(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            manual(&unsaved, true),
        )
        .await;

    let error = format!("{:#}", refused.unwrap_err());
    assert!(error.contains("a move cannot take it along"), "{error}");
    assert!(workspace.path.exists());
}

#[tokio::test]
async fn removal_takes_a_worktree_only_spaces_below_it_hold_too() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let new = crate::workspace::NewWorkspace {
        parent: workspace.id.clone(),
        ..Default::default()
    };
    let child = (manager.spaces)
        .create_workspace_with(
            &*manager,
            workspace.repository_id(),
            "child".into(),
            None,
            new,
        )
        .await
        .unwrap();
    let worktree = workspace.repository.worktree.id.clone();
    let (child_id, held) = (child.id.clone(), worktree.clone());
    (manager.store)
        .write(move |tx| {
            let read = crate::model::Access::Read;
            crate::accesses::records::grant(
                tx,
                &child_id,
                &held,
                read,
                Some(crate::model::WorktreeHold::default()),
            );
            Ok(())
        })
        .await
        .unwrap();
    let unsaved = UnsavedWork::default();
    let removal = Removal::Manual {
        unsaved: &unsaved,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on: false,
    };

    (manager.spaces)
        .remove(&*manager, &SpaceSelector::id(&workspace.id), removal)
        .await
        .unwrap();

    assert!(!workspace.path.exists());
    let state = manager.store.state();
    assert!(shoal_store::spaces::worktree_row(&state, &worktree).is_none());
    let removed = manager
        .spaces
        .removed_space(&SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(removed.worktree.is_some(), "{removed:?}");
}

async fn child_of(manager: &Fixture, parent: &Workspace, name: &str) -> Workspace {
    let new = crate::workspace::NewWorkspace {
        parent: parent.id.clone(),
        ..Default::default()
    };
    (manager.spaces)
        .create_workspace_with(&**manager, parent.repository_id(), name.into(), None, new)
        .await
        .unwrap()
}

async fn hold(manager: &Fixture, holder: &shoal_ids::space_ids::SpaceId, workspace: &Workspace) {
    let (holder, held) = (holder.clone(), workspace.repository.worktree.id.clone());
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
}

#[tokio::test]
async fn a_parent_s_removal_takes_a_worktree_a_sibling_holds_too() {
    let (manager, parent) = workspace_of_kind(false).await;
    let first = child_of(&manager, &parent, "a-first").await;
    let second = child_of(&manager, &parent, "b-second").await;
    hold(&manager, &second.id, &first).await;
    let unsaved = UnsavedWork::default();
    let removal = Removal::Manual {
        unsaved: &unsaved,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on: false,
    };

    (manager.spaces)
        .remove(&*manager, &SpaceSelector::id(&parent.id), removal)
        .await
        .unwrap();

    assert!(!first.path.exists());
    let state = manager.store.state();
    let worktree = &first.repository.worktree.id;
    assert!(shoal_store::spaces::worktree_row(&state, worktree).is_none());
}

fn converted_chat() -> crate::conversions::pending::ConvertedChat {
    crate::conversions::pending::ConvertedChat {
        agent: "claude".into(),
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    }
}

#[tokio::test]
async fn converting_a_workspace_takes_its_worktree_from_a_child_that_holds_it() {
    let (manager, parent) = workspace_of_kind(false).await;
    let child = child_of(&manager, &parent, "child").await;
    hold(&manager, &child.id, &parent).await;

    (manager.spaces)
        .convert_worktree_to_chat(
            &*manager,
            &parent.id,
            &converted_chat(),
            crate::stops::HandoverHold::Free,
        )
        .await
        .unwrap();

    assert!(!parent.path.exists());
    let state = manager.store.state();
    let worktree = &parent.repository.worktree.id;
    assert!(shoal_store::spaces::worktree_row(&state, worktree).is_none());
    assert_eq!(shoal_store::spaces::worktree_of(&state, &parent.id), None);
    let removed =
        crate::worktree_removals::records::read(&state, worktree).expect("a record keeps it");
    assert_eq!(
        removed.worker.map(|worker| worker.space_id).as_ref(),
        Some(&parent.id)
    );
    let spaces: Vec<_> = (removed.accesses.iter())
        .map(|access| (&access.space_id, access.hold.is_some()))
        .collect();
    assert!(spaces.contains(&(&child.id, true)), "{spaces:?}");
}

#[tokio::test]
async fn a_conversion_keeps_the_space_s_hold_on_another_worktree() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let other = manager
        .create_workspace(workspace.repository_id(), "other".into(), None, None, None)
        .await
        .unwrap();
    hold(&manager, &workspace.id, &other).await;

    (manager.spaces)
        .convert_worktree_to_chat(
            &*manager,
            &workspace.id,
            &converted_chat(),
            crate::stops::HandoverHold::Free,
        )
        .await
        .unwrap();

    assert!(!workspace.path.exists() && other.path.exists());
    let state = manager.store.state();
    let read =
        crate::accesses::records::worktree_ids(&state, &workspace.id, crate::model::Access::Read);
    assert_eq!(read, std::slice::from_ref(&other.repository.worktree.id));
}

#[tokio::test]
async fn manual_removal_rechecks_creation_after_taking_the_git_gate() -> anyhow::Result<()> {
    use shoal_daemon_base::claims::{ClaimKind, Wanted};
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let workspace = manager
        .spaces
        .create_workspace_with(
            &*manager,
            &repo.id,
            "pending".into(),
            None,
            crate::workspace::NewWorkspace {
                pending: true,
                ..Default::default()
            },
        )
        .await?;
    let git = manager.gates.lock_git(workspace.repository_id()).await;
    let selector = SpaceSelector::id(&workspace.id);
    let removing = manager.spaces.remove_selected(
        &*manager,
        &selector,
        UnsavedWork::default(),
        InspectionPolicy::GitOnly,
    );
    tokio::pin!(removing);
    tokio::select! {
        result = &mut removing => anyhow::bail!("removal passed the Git gate: {result:?}"),
        _ = guard("the creation claim's release", manager.spaces.claims.creation_unclaimed.notified()) => {}
    }
    let creation = manager
        .spaces
        .claims
        .try_take(Wanted::exclusive(
            ClaimKind::Creation,
            [&workspace.repository.worktree.id],
        ))
        .await?
        .ok_or_else(|| anyhow::anyhow!("the deferred attempt could not claim creation"))?;
    drop(git);
    tokio::select! {
        result = &mut removing => anyhow::bail!("removal passed active seeding: {result:?}"),
        _ = guard("a refused claim", manager.spaces.claims.refused.notified()) => {}
    }
    let seed = manager
        .gates
        .try_lock_git(workspace.repository_id())
        .expect("the seed build must be able to check out while creation is active");
    drop(seed);
    creation.release().await?;
    let removed = guard("the removal", removing).await?;
    assert!(removed.removed);
    assert!(!workspace.path.exists());
    Ok(())
}

#[tokio::test]
async fn manual_removal_stops_work_that_holds_the_git_gate() -> anyhow::Result<()> {
    let stopping = crate::stand_in::stops::ReleasingGit::default();
    let supplied = stopping.clone();
    let (manager, workspace) = fixture_supplying(move |daemon| {
        Supplied::alone(daemon);
        daemon.stops = Box::new(supplied.clone());
    })
    .await;
    *stopping.git.lock().await = Some(manager.gates.lock_git(workspace.repository_id()).await);
    let selector = SpaceSelector::id(&workspace.id);
    let removing = manager.spaces.remove_selected(
        &*manager,
        &selector,
        UnsavedWork::default(),
        InspectionPolicy::GitOnly,
    );
    let removed = guard("the removal", removing).await?;
    assert!(removed.removed);
    assert!(stopping.git.lock().await.is_none());
    assert!(!workspace.path.exists());
    Ok(())
}

#[tokio::test]
async fn removal_retry_keeps_verified_completion_after_worktree_deletion() {
    let (manager, workspace) = verified_removal().await;
    let space = crate::model::Space::from(workspace.clone());
    let moved = workspace.path.with_extension("gone");
    fs::rename(&workspace.path, &moved).unwrap();
    manager
        .spaces
        .save_removal_completion(&space, true, None)
        .await
        .unwrap();
    assert!(shoal_store::removed_spaces::completed(
        &manager.store.state(),
        &space.id
    ));
    fs::rename(moved, &workspace.path).unwrap();
}

#[tokio::test]
async fn retry_after_git_disowns_the_directory_preserves_verified_completion() {
    let (manager, workspace) = verified_removal().await;
    fs::remove_dir_all(workspace.checkout.git_dir().unwrap()).unwrap();
    remove_kept_leftover(&manager, &workspace).await;
    assert!(shoal_store::removed_spaces::completed(
        &manager.store.state(),
        &workspace.id
    ));
}

async fn verified_removal() -> (Fixture, Workspace) {
    use shoal_store::removed_spaces::{completed, completed_ids};
    let (manager, workspace) = fixture().await;
    let space = crate::model::Space::from(workspace.clone());
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&space.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    manager
        .spaces
        .save_removal_completion(&space, true, None)
        .await
        .unwrap();
    assert!(completed(&manager.store.state(), &space.id));
    let reported = completed_ids(&manager.store.state());
    assert!(!reported.contains(&space.id), "{reported:?}");
    (manager, workspace)
}

#[tokio::test]
async fn a_failed_removal_forgets_the_record_of_a_worktree_still_there() {
    let (manager, workspace, _, _) = worker_gone_with_readers().await;
    let worktree = workspace.repository.worktree.id.clone();
    let cause = crate::model::CheckpointCause::Removal;
    let checkpoint = (manager.spaces)
        .checkpoint(&*manager, &workspace, cause, None)
        .await
        .unwrap();
    let kept = *crate::restore::records::kept_worktree(
        &manager.store.state(),
        &workspace.repository.worktree,
        checkpoint,
    )
    .unwrap();
    let keep = |kept: crate::model::KeptWorktree| {
        let store = manager.store.clone();
        async move {
            (store)
                .write(move |tx| {
                    crate::worktree_removals::records::keep(tx, &kept, None);
                    Ok(())
                })
                .await
                .unwrap()
        }
    };
    keep(kept.clone()).await;

    (manager.spaces)
        .forget_record_of_kept_worktree(&workspace)
        .await;
    let forgotten = crate::worktree_removals::records::read(&manager.store.state(), &worktree);
    keep(kept).await;
    fs::remove_dir_all(&workspace.path).unwrap();
    (manager.spaces)
        .forget_record_of_kept_worktree(&workspace)
        .await;

    assert!(forgotten.is_none());
    let state = manager.store.state();
    assert!(crate::worktree_removals::records::read(&state, &worktree).is_some());
}

/// The worktree of `workspace`, which `keeper` reads, as a replica whose
/// worker went, made from a snapshot with an untracked file.
async fn replica_kept_by(manager: &Fixture, workspace: &Workspace) -> Workspace {
    let keeper = manager
        .create_workspace(workspace.repository_id(), "keeper".into(), None, None, None)
        .await
        .unwrap();
    hold(manager, &keeper.id, workspace).await;
    let unsaved = UnsavedWork::default();
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .remove(&**manager, &selector, manual(&unsaved, false))
        .await
        .unwrap();
    let worktree = workspace.repository.worktree.id.clone();
    std::fs::write(workspace.path.join("home.txt"), "from the home\n").unwrap();
    let files = crate::git::checkpoint::Files::All;
    let snapshot = crate::git::checkpoint::snapshot(&workspace.path, "home", files)
        .await
        .unwrap();
    let replica = crate::replicas::records::StoredReplica {
        worktree_id: worktree,
        home: "desktop".to_owned().into(),
        head: snapshot.head,
        branch: None,
        files: snapshot.commit,
        synced: Some(0),
        home_gone: None,
    };
    (manager.store)
        .write(move |tx| {
            crate::replicas::records::record_replica(tx, replica);
            Ok(())
        })
        .await
        .unwrap();
    keeper
}

#[tokio::test]
async fn a_moved_reader_leaves_its_replica_behind_with_no_removal_record() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = replica_kept_by(&manager, &workspace).await;
    let unsaved = UnsavedWork::default();

    (manager.spaces)
        .remove(
            &*manager,
            &SpaceSelector::id(&keeper.id),
            manual(&unsaved, true),
        )
        .await
        .unwrap();

    let worktree = &workspace.repository.worktree.id;
    let state = manager.store.state();
    assert!(!workspace.path.exists());
    assert!(shoal_store::spaces::worktree_row(&state, worktree).is_none());
    assert!(!crate::worktree_removals::records::keeps(&state, worktree));
}

#[tokio::test]
async fn the_last_reader_s_release_removes_a_replica_for_every_space() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = replica_kept_by(&manager, &workspace).await;
    let worktree = &workspace.repository.worktree.id;

    (manager.spaces)
        .release_worktree(&*manager, &keeper.id, worktree)
        .await
        .unwrap();

    let state = manager.store.state();
    assert!(!workspace.path.exists());
    assert!(crate::accesses::records::accessors(&state, worktree).is_empty());
    assert!(!crate::worktree_removals::records::keeps(&state, worktree));
}

#[tokio::test]
async fn a_replica_changed_since_it_was_made_keeps_its_change_from_a_release() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = replica_kept_by(&manager, &workspace).await;
    std::fs::write(workspace.path.join("home.txt"), "changed here\n").unwrap();
    let worktree = &workspace.repository.worktree.id;

    let released = (manager.spaces)
        .release_worktree(&*manager, &keeper.id, worktree)
        .await;

    assert!(released.is_err(), "{released:?}");
    assert!(workspace.path.join("home.txt").exists());
}

#[tokio::test]
async fn a_replica_holding_what_it_synced_from_its_home_goes_with_its_release() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = replica_kept_by(&manager, &workspace).await;
    let worktree = workspace.repository.worktree.id.clone();
    std::fs::write(workspace.path.join("home.txt"), "synced from the home\n").unwrap();
    std::fs::remove_file(workspace.path.join("tracked")).unwrap();
    let scan = crate::git::synced_files::scan(&workspace.path)
        .await
        .unwrap();
    let synced =
        crate::worktree_sync::records::StoredReplicaSync::made_from(&worktree, 1, scan.tree);
    (manager.store)
        .write(move |tx| {
            crate::worktree_sync::records::record_replica(tx, synced);
            Ok(())
        })
        .await
        .unwrap();

    (manager.spaces)
        .release_worktree(&*manager, &keeper.id, &worktree)
        .await
        .unwrap();

    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn removing_a_reader_takes_its_changed_replica_only_when_it_deletes_all_unsaved_work() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = replica_kept_by(&manager, &workspace).await;
    std::fs::write(workspace.path.join("home.txt"), "changed here\n").unwrap();
    let selector = SpaceSelector::id(&keeper.id);

    let seen = UnsavedWork::default();
    let refused = (manager.spaces)
        .remove(&*manager, &selector, manual(&seen, false))
        .await
        .unwrap_err();
    let path = workspace.path.display().to_string();
    assert!(format!("{refused:#}").contains(&path), "{refused:#}");
    assert!(workspace.path.join("home.txt").exists());

    let all = UnsavedWork::All;
    (manager.spaces)
        .remove(&*manager, &selector, manual(&all, false))
        .await
        .unwrap();
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn a_worktree_stays_until_its_removal_record_is_on_the_disk() {
    let (manager, workspace) = fixture().await;
    let scratch = workspace.path.join("scratch");
    fs::write(&scratch, "notes\n").unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let removal = Removal::Manual {
        unsaved: &UnsavedWork::All,
        inspection: InspectionPolicy::GitOnly,
        taking: None,
        for_repository: None,
        moved: None,
        lives_on: false,
    };
    manager.store.fail_syncs();

    let removed = (manager.spaces.remove(&*manager, &selector, removal)).await;

    let error = removed.expect_err("the removal is refused");
    assert!(format!("{error:#}").contains("fails syncs"), "{error:#}");
    assert_eq!(fs::read_to_string(&scratch).unwrap(), "notes\n");
}

/// The hub's answer lists the worktree of `workspace` without a home.
async fn lose_home(manager: &Fixture, workspace: &Workspace) {
    let numbering = shoal_protocol::hub::worktrees::WorktreeNumbering {
        homeless: vec![workspace.repository.worktree.id.clone()],
        ..Default::default()
    };
    (manager.store)
        .write(move |tx| {
            crate::replicas::homeless::mark(tx, &numbering);
            Ok(())
        })
        .await
        .unwrap();
}

fn told(manager: &Fixture, space: &Workspace) -> Vec<String> {
    let state = manager.store.state();
    let unread = shoal_daemon_base::alerts::unread_of(&state, Some(&space.id));
    (unread.into_iter())
        .map(|alert| alert.resent())
        .filter(|alert| alert.kind == crate::notifications::AlertKind::ReadEnded)
        .map(|alert| alert.message.clone())
        .collect()
}

#[tokio::test]
async fn a_replica_whose_home_lost_the_worktree_goes_and_its_spaces_hear() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = replica_kept_by(&manager, &workspace).await;
    let worktree = &workspace.repository.worktree.id;
    let end = || manager.spaces.end_homeless_replicas(&*manager);

    end().await.unwrap();
    assert!(workspace.path.exists());
    lose_home(&manager, &workspace).await;
    end().await.unwrap();

    let state = manager.store.state();
    assert!(!workspace.path.exists());
    assert!(crate::accesses::records::accessors(&state, worktree).is_empty());
    let told = told(&manager, &keeper);
    assert_eq!(told.len(), 1, "{told:?}");
}

#[tokio::test]
async fn a_changed_replica_whose_home_lost_the_worktree_stays_until_its_change_goes() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = replica_kept_by(&manager, &workspace).await;
    std::fs::write(workspace.path.join("home.txt"), "changed here\n").unwrap();
    let end = || manager.spaces.end_homeless_replicas(&*manager);
    lose_home(&manager, &workspace).await;

    end().await.unwrap();
    end().await.unwrap();

    let stays = told(&manager, &keeper);
    let path = workspace.path.display().to_string();
    assert!(
        matches!(&stays[..], [stays] if stays.contains(&path)),
        "{stays:?}"
    );
    assert!(workspace.path.join("home.txt").exists());
    std::fs::write(workspace.path.join("home.txt"), "from the home\n").unwrap();
    end().await.unwrap();
    assert!(!workspace.path.exists());
}

/// `keeper` comes to work in the replica of `workspace`, with an agent.
async fn work_with_agent(manager: &Fixture, keeper: &Workspace, workspace: &Workspace) {
    let (space, worktree) = (keeper.id.clone(), workspace.repository.worktree.id.clone());
    (manager.store)
        .write(move |tx| {
            let write = crate::model::Access::Write;
            crate::accesses::records::grant(tx, &space, &worktree, write, None);
            crate::spaces::records::work_in(tx, &space, Some(&worktree));
            Ok(())
        })
        .await
        .unwrap();
    manager.run_agent(&keeper.id).await;
}

fn leaves(manager: &Fixture, space: &Workspace) -> bool {
    crate::conversions::pending::conversion(&manager.store.state(), &space.id)
        .unwrap()
        .is_some()
}

#[tokio::test]
async fn an_agent_works_on_in_a_changed_replica_whose_home_lost_the_worktree() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = replica_kept_by(&manager, &workspace).await;
    work_with_agent(&manager, &keeper, &workspace).await;
    std::fs::write(workspace.path.join("home.txt"), "changed here\n").unwrap();
    let end = || manager.spaces.end_homeless_replicas(&*manager);
    lose_home(&manager, &workspace).await;

    end().await.unwrap();
    end().await.unwrap();

    assert!(!leaves(&manager, &keeper));
    let stays = told(&manager, &keeper);
    assert!(
        matches!(&stays[..], [stays] if stays.contains("which its home lacks")),
        "{stays:?}"
    );
    std::fs::write(workspace.path.join("home.txt"), "from the home\n").unwrap();
    end().await.unwrap();
    assert!(leaves(&manager, &keeper));
}

#[tokio::test]
async fn a_space_that_failed_to_leave_a_replica_without_a_home_is_not_asked_again() {
    let (manager, workspace) = workspace_of_kind(false).await;
    let keeper = replica_kept_by(&manager, &workspace).await;
    work_with_agent(&manager, &keeper, &workspace).await;
    let end = || manager.spaces.end_homeless_replicas(&*manager);
    lose_home(&manager, &workspace).await;
    end().await.unwrap();
    assert!(leaves(&manager, &keeper));

    let space = keeper.id.clone();
    (manager.store)
        .write(move |tx| crate::conversions::pending::forget(tx, &space))
        .await
        .unwrap();
    end().await.unwrap();

    assert!(!leaves(&manager, &keeper));
    assert!(workspace.path.exists());
}
