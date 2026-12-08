use crate::daemon::scope::Access;
use std::sync::Arc;

use crate::daemon::resources::{LockMode, RepositoryView, ResourceLease, Scope};
use crate::{
    daemon::{
        Manager,
        notifications::AlertKind,
        test_support::{commit, git, manager, repository},
    },
    model::Repository,
    removal::{InspectionPolicy, UnsavedWork},
};
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::space_names::SpaceSelector;

/// A clone registered in place and then marked as a contribution. Its
/// path is canonical, as a clone's under `root_dir` is.
async fn contribution(manager: &Arc<Manager>, root: &std::path::Path) -> Repository {
    let upstream = repository(root, "upstream");
    let clone = root.join("repo");
    git(
        root,
        &[
            "clone",
            "-q",
            upstream.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let checkout = std::fs::canonicalize(clone).unwrap();
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let id = repo.id.clone();
    manager
        .store
        .write(move |db| {
            db.execute("UPDATE repositories SET contribution=1 WHERE id=?1", [id])?;
            Ok(())
        })
        .await
        .unwrap();
    manager.repositories.repository(&repo.id).await.unwrap()
}

async fn registered(manager: &Manager, repo: &Repository) -> bool {
    let repos = manager.repositories.list().await.unwrap();
    repos.iter().any(|other| other.id == repo.id)
}

#[tokio::test]
async fn a_borrowed_contribution_stays_available() {
    let (root, manager) = manager().await;
    let repo = contribution(&manager, root.path()).await;
    let other = repository(root.path(), "other");
    let other = manager
        .repositories
        .register(other.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let borrower = manager
        .create_workspace(&other.id, "borrower".into(), None, None, None)
        .await
        .unwrap();
    let lease = ResourceLease {
        repository: Some(RepositoryView {
            id: repo.id.clone(),
            path: repo.path.clone(),
        }),
        mode: LockMode::Permit,
        id: "lease".into(),
        workspace_id: borrower.id,
        scope: Scope::Global,
        pool: "pool".into(),
        name: "default".into(),
        resource: "one".into(),
        reason: None,
        created_at: shoal_protocol::time::UnixTime::from_seconds(0),
        acquirer: Acquirer::User,
    };
    let granted = lease.clone();
    manager
        .store
        .write(move |db| {
            let definition = shoal_leases::resources::Definition {
                capacity: 1,
                reason: None,
                resources: Default::default(),
            };
            shoal_leases::resources::record_granted(db, &granted, &definition)
        })
        .await
        .unwrap();
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(registered(&manager, &repo).await);
    // No removal began, so new work in it is still accepted.
    manager
        .repositories
        .ensure_available(&repo.id)
        .await
        .unwrap();
    manager
        .store
        .write(move |db| {
            assert!(shoal_leases::resources::forget_granted(db, &lease));
            Ok(())
        })
        .await
        .unwrap();
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(!registered(&manager, &repo).await);
}

#[tokio::test]
async fn new_work_is_refused_once_a_contribution_removal_begins() {
    let (root, manager) = manager().await;
    let repo = contribution(&manager, root.path()).await;
    let registry = manager.claims.registry().await.unwrap();
    assert!(
        manager
            .repositories
            .begin_contribution_removal(&repo, &registry)
            .await
            .unwrap()
    );
    drop(registry);
    manager
        .start_chat((&repo.id).into(), "chat-1".into(), "claude".into(), None)
        .await
        .unwrap_err();
    manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap_err();
    // The interrupted removal finishes on the next sweep.
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(!registered(&manager, &repo).await);
}

#[tokio::test]
async fn a_held_contribution_stays_until_its_connection_closes() {
    use crate::protocol::{Body, Response};
    let (root, manager) = manager().await;
    let repo = contribution(&manager, root.path()).await;
    let (mut client, server) = tokio::net::UnixStream::pair().unwrap();
    let guard = Arc::new(tokio::sync::RwLock::new(())).read_owned().await;
    let held = tokio::spawn(crate::daemon::requests::repositories::contributions::hold(
        server,
        1,
        manager.clone(),
        repo.id.clone(),
        guard,
    ));
    let response: Response = crate::protocol::read(&mut client).await.unwrap();
    assert!(matches!(response.body, Body::Ok), "{:?}", response.body);
    // The fixture's grace period is over at once.
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(registered(&manager, &repo).await);
    drop(client);
    held.await.unwrap().unwrap();
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(!registered(&manager, &repo).await);
}

#[tokio::test]
async fn a_contribution_goes_once_its_workspaces_and_checkpoints_are_gone() {
    let (root, manager) = manager().await;
    let repo = contribution(&manager, root.path()).await;
    let checkout = repo.path.clone();
    // Removal forgets the checkout's trust.
    let claude = manager.paths.home.join(".claude.json");
    let trusted = checkout.clone();
    let projects = serde_json::json!({"projects": {trusted.to_str().unwrap(): {"hasTrustDialogAccepted": true}}});
    std::fs::write(&claude, projects.to_string()).unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(
        registered(&manager, &repo).await,
        "a workspace keeps the contribution"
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
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(
        registered(&manager, &repo).await,
        "a removal's checkpoint keeps it"
    );

    manager
        .store
        .write(|db| {
            db.execute_batch(
                "UPDATE checkpoints SET expires_at=0; UPDATE removed_spaces SET expires_at=0;",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    manager.spaces.expire_checkpoints(&*manager).await.unwrap();
    // Upstream moving on after the last workspace leaves nothing here unkept.
    let upstream = root.path().join("upstream");
    std::fs::write(upstream.join("later"), "later\n").unwrap();
    commit(&upstream, "later");
    // Work left in the checkout, such as a chat's, keeps it too.
    let left = checkout.join("notes");
    std::fs::write(&left, "unsaved\n").unwrap();
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(registered(&manager, &repo).await, "checkout work keeps it");
    std::fs::remove_file(&left).unwrap();
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(!registered(&manager, &repo).await);
    assert!(!checkout.exists());
    let config = std::fs::read_to_string(&claude).unwrap();
    assert!(!config.contains(trusted.to_str().unwrap()), "{config}");
    let notifications = manager.notifications.list(false, 10).await.unwrap();
    assert!(
        notifications
            .iter()
            .any(|notification| notification.kind == AlertKind::RepositoryRemoved)
    );
}

#[tokio::test]
async fn an_ended_chats_files_keep_a_contribution_until_they_expire() {
    let (root, manager) = manager().await;
    let repo = contribution(&manager, root.path()).await;
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let report = root.path().join("report.md");
    std::fs::write(&report, "Plan").unwrap();
    manager
        .spaces
        .add_attached_files(
            &*manager,
            &SpaceSelector::id(&chat.id),
            vec![report.into()],
            &crate::daemon::workspace_files::Attacher::User,
        )
        .await
        .unwrap();
    manager.agents.end_executions(&*manager, &chat.id).await;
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
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(
        registered(&manager, &repo).await,
        "the removed chat's files and removal record keep it"
    );

    manager
        .store
        .write(|db| {
            db.execute("UPDATE removed_space_files SET expires_at=0", [])?;
            db.execute("UPDATE removed_spaces SET expires_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(!registered(&manager, &repo).await);
}

#[tokio::test]
async fn a_scoped_caller_resumes_a_hold_only_where_it_administers_directly() {
    use crate::daemon::{scope::Caller, test_support::chat};
    use crate::protocol::RepositoryMethod;
    let (root, manager) = manager().await;
    let repo = contribution(&manager, root.path()).await;
    let config = "[modes.chat.permissions]\nadmin = 'deny'\n\
                  [modes.worker.permissions]\nadmin = 'propose'\n\
                  [modes.plan.permissions]\nadmin = 'direct'\n";
    (manager.write_local_config(&repo.id, Some(config.into())))
        .await
        .unwrap();
    // A resumed hold proves no registration, so it never waits for approval.
    for (mode, allowed) in [("chat", false), ("worker", false), ("plan", true)] {
        let space = chat(&manager, mode, mode, Some(&repo), None).await;
        let caller = Caller {
            space_id: space.id,
            execution: None,
            granted: None,
            access: Access::Full,
            vouched: None,
        };
        let token = format!("scope-{mode}");
        manager
            .agents
            .executions()
            .issue_scope(token.clone().into(), caller)
            .await;
        let mut method = RepositoryMethod::HoldContribution {
            repository: repo.id.clone(),
        };
        let authorized =
            crate::daemon::scope::authorize(&manager, Some(&token.into()), &mut method).await;
        assert_eq!(authorized.is_ok(), allowed, "{mode}");
    }
}

/// A CI job protection stopped keeps its contribution until its rerun.
#[tokio::test]
async fn a_contribution_stays_while_a_stopped_job_waits_to_rerun() {
    let (root, manager) = manager().await;
    let repo = contribution(&manager, root.path()).await;
    let job = shoal_runner::test_support::StoppedJob {
        run: "https://forge.example/team/repo/actions/runs/6"
            .parse()
            .unwrap(),
        id: shoal_forge_types::numbers::JobId::new(8),
        name: "rust".to_owned(),
        repository_id: repo.id.clone(),
        stopped_at: shoal_protocol::time::UnixTime::from_seconds(0),
        cut_off_by: None,
    };
    manager
        .store
        .write(move |tx| shoal_runner::test_support::stopped_job(tx, &job))
        .await
        .unwrap();
    manager
        .repositories
        .sweep_contributions(&*manager)
        .await
        .unwrap();
    assert!(registered(&manager, &repo).await);
}
