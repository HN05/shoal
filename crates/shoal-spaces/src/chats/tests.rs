use crate::model::Repository;
use crate::model::Workspace;
use crate::stand_in::Fixture;
use crate::state::WorkspaceState;
use shoal_core::test_support::repository;

use shoal_protocol::space_names::SpaceSelector;

/// A registered repository with the ready workspace `worker`.
async fn workspace(root: &std::path::Path, manager: &Fixture) -> (Repository, Workspace) {
    let checkout = repository(root, "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    (repo, workspace)
}
/// A chat runs the diff itself in the path the diff base names, so the base
/// names only the workspace's own worktree.
#[tokio::test]
async fn the_diff_base_names_only_the_workspaces_own_worktree() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let (repo, workspace) = workspace(temp.path(), &manager).await;
    let base = manager
        .spaces
        .diff_base(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert_eq!(base.path, workspace.path);
    // A clone at its path has the same history, so only the ownership check
    // tells it apart.
    std::fs::rename(&workspace.path, temp.path().join("moved")).unwrap();
    let clone = [repo.path.as_os_str(), workspace.path.as_os_str()].map(|p| p.to_str().unwrap());
    crate::stand_in::git(temp.path(), &["clone", "-q", clone[0], clone[1]]);
    crate::stand_in::git(&workspace.path, &["checkout", "-q", "-b", "worker"]);
    assert!(
        manager
            .spaces
            .diff_base(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_space_reads_only_a_ready_workspace_with_its_worktree() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let (_, workspace) = workspace(temp.path(), &manager).await;
    let selected = SpaceSelector::id(&workspace.id);
    let start = |name: &'static str| manager.reader_of(&selected, name);
    let moved = temp.path().join("moved");
    std::fs::rename(&workspace.path, &moved).unwrap();
    assert!(start("missing").await.is_err());
    // Another directory at its path is not its worktree.
    std::fs::create_dir(&workspace.path).unwrap();
    crate::stand_in::git(&workspace.path, &["init", "-q"]);
    assert!(start("replaced").await.is_err());
    std::fs::remove_dir_all(&workspace.path).unwrap();
    std::fs::rename(&moved, &workspace.path).unwrap();

    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_store::test_support::lifecycles::put_workspace(db, &id, WorkspaceState::Failed)
        })
        .await
        .unwrap();
    assert!(start("failed").await.is_err());
    assert!(manager.spaces.chats().await.unwrap().is_empty());
}

#[tokio::test]
async fn chats_and_workspaces_may_share_a_name() {
    let manager = Fixture::new().await;
    let (repo, worker) = workspace(manager.root.path(), &manager).await;

    // A chat takes a workspace's name or another chat's, unchanged.
    let first = manager.chat("worker", "chat", Some(&repo), None).await;
    let second = manager.chat("worker", "chat", Some(&repo), None).await;
    let names = (first.name.as_str(), second.name.as_str());
    assert_eq!(names, ("worker", "worker"));
    assert_ne!(first.id, second.id);

    // A workspace on another branch keeps the name its branch gives, and a
    // branch rename leaves the name as it was.
    let talk = manager.create_workspace(&repo.id, "talk".into(), None, None, None);
    assert_eq!(talk.await.unwrap().name, "talk");
    let selector = SpaceSelector::id(&worker.id);
    let renamed = manager
        .spaces
        .rename_branch(&*manager, &selector, "renamed", None);
    let renamed = renamed.await.unwrap();
    let branch = renamed.branch().map(shoal_refs::BranchName::as_str);
    assert_eq!((renamed.name.as_str(), branch), ("worker", Some("renamed")));
}

/// A registered repository with the chat `talk`.
async fn chat(manager: &Fixture) -> (Repository, crate::model::Space) {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    let chat = manager.chat("talk", "chat", Some(&repo), None).await;
    (repo, chat)
}

#[tokio::test]
async fn a_workspace_whose_creation_fails_stays_below_the_chat_that_opened_it() {
    let manager = Fixture::new().await;
    let (repo, chat) = chat(&manager).await;
    // A base that does not resolve fails the worktree after the record.
    manager
        .spaces
        .create_workspace_below(
            &*manager,
            repo.id.clone().into(),
            "broken".into(),
            Some("does-not-exist".into()),
            Default::default(),
            chat.id.clone(),
        )
        .await
        .unwrap_err();
    // It is the chat's to inspect and remove, and goes with the chat.
    let selector = manager.named("broken").await;
    let broken = manager.spaces.workspace(&selector).await.unwrap();
    assert_eq!(broken.state, WorkspaceState::Failed);
    assert_eq!(broken.parent.map(|parent| parent.id), Some(chat.id));
}

/// A chat recorded in `mode` as `name`, below `parent`.
fn new_chat(
    name: &str,
    mode: &str,
    parent: Option<&shoal_ids::space_ids::SpaceId>,
) -> crate::chats::NewSpaceRecord {
    crate::chats::NewSpaceRecord {
        pooled: None,
        disposable: false,
        priority: None,
        narrowing: Default::default(),
        mode: mode.into(),
        name: name.into(),
        agent: "claude".into(),
        origin: None,
        parent: shoal_ids::space_ids::SpaceId::or_root(parent),
    }
}

#[tokio::test]
async fn a_chat_being_removed_takes_no_new_space() {
    let manager = Fixture::new().await;
    let (repo, chat) = chat(&manager).await;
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
            chat.id.clone(),
        )
        .await
        .unwrap_err();
    manager
        .spaces
        .create_commit_workspace(
            &*manager,
            repo.id.clone().into(),
            (chat.id.clone(), crate::scope::Caller::root()),
            crate::protocol::CommitStart::Revision(None),
            Default::default(),
        )
        .await
        .unwrap_err();
    let start = new_chat("late-chat", "chat", Some(&chat.id));
    let recorded = (manager.spaces).record_space_without_worktree(
        &*manager,
        Some(repo.id.clone().into()),
        start,
    );
    recorded.await.unwrap_err();
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
    let chats = manager.spaces.chats().await.unwrap();
    assert_eq!(chats.len(), 1, "{chats:?}");
}

#[tokio::test]
async fn a_chat_records_the_mode_its_agent_started_in() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    let start = new_chat("repo-plan-7", "plan", None);
    let recorded = (manager.spaces).record_space_without_worktree(
        &*manager,
        Some(repo.id.clone().into()),
        start,
    );
    assert_eq!(recorded.await.unwrap().agent_mode(), "plan");
    let chats = manager.spaces.chats().await.unwrap();
    assert_eq!(chats[0].agent_mode(), "plan");
}
