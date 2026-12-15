use crate::model::EventCause;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::{
    events::{EventItem, EventKind},
    model::{CleanupReason, RefWorktree, SpaceRef, Workspace},
    removal::{InspectionPolicy, UnsavedWork},
};
use shoal_core::test_support::repository;
use shoal_daemon_base::callers::Access;
use shoal_daemon_base::callers::reach::{Need, Reading};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

fn space(workspace: &Workspace) -> SpaceRef {
    SpaceRef {
        id: workspace.id.clone(),
        name: workspace.name.clone(),
        worktree: Some(RefWorktree {
            branch: workspace.branch().cloned(),
        }),
    }
}

#[tokio::test]
async fn splitting_records_the_parent_and_removal_takes_the_subtree_first() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let root = manager
        .create_workspace(&repo.id, "root".into(), None, None, None)
        .await
        .unwrap();
    let middle = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&root.id),
            "middle".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    // A base naming the parent's branch stacks the child on it too.
    let leaf = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&middle.id),
            "leaf".into(),
            Some("middle".into()),
            Default::default(),
        )
        .await
        .unwrap();
    assert_eq!(middle.parent, Some(space(&root)));
    assert_eq!(leaf.parent, Some(space(&middle)));
    assert_eq!(leaf.base_writer().map(|base| &base.id), Some(&middle.id));
    assert_eq!(
        manager
            .spaces
            .workspace(&manager.named("root").await)
            .await
            .unwrap()
            .children,
        [space(&middle)]
    );
    assert_eq!(
        manager.spaces.subtree(&root.id).await.unwrap(),
        [root.id.clone(), middle.id.clone(), leaf.id.clone()]
    );
    assert!(
        manager
            .spaces
            .within_subtree(&root.id, &leaf.id)
            .await
            .unwrap()
    );
    assert!(
        !manager
            .spaces
            .within_subtree(&leaf.id, &root.id)
            .await
            .unwrap()
    );

    // Neither the leaf's hold nor its unsaved file keeps it; a checkpoint
    // keeps the file.
    manager
        .spaces
        .acquire_hold(
            &*manager,
            &SpaceSelector::id(&leaf.id),
            "editor".into(),
            None,
            crate::model::HoldPlacer::User,
        )
        .await
        .unwrap();
    std::fs::write(leaf.path.join("draft.txt"), "draft").unwrap();
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&root.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(removed.children, ["leaf", "middle"]);
    for workspace in [&root, &middle, &leaf] {
        assert!(
            manager
                .spaces
                .find_space(&workspace.id)
                .await
                .unwrap()
                .is_none()
        );
        assert!(!workspace.path.exists());
    }
    let restorable: Vec<_> = manager
        .spaces
        .removed_workspaces()
        .await
        .unwrap()
        .into_iter()
        .map(|removed| removed.name)
        .collect();
    for name in ["root", "middle", "leaf"] {
        assert!(restorable.iter().any(|removed| removed == name), "{name}");
    }

    let events = manager.space_events(None, 100).await.unwrap();
    let removals: Vec<_> = events
        .iter()
        .filter_map(|item| match item {
            EventItem::Event(event) if event.details.kind() == EventKind::Removed => {
                Some((event.details.name.to_string(), event.details.cause))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        removals,
        [
            ("leaf".to_owned(), Some(EventCause::Parent)),
            ("middle".to_owned(), Some(EventCause::Parent)),
            ("root".to_owned(), Some(EventCause::Manual)),
        ]
    );
}

#[tokio::test]
async fn a_child_that_cannot_go_retains_its_parent() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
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
    let _held = manager
        .spaces
        .reserve_lifecycle(&child.id, crate::state::WorkspaceState::Removing)
        .await
        .unwrap();
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&parent.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await;
    assert!(removed.is_err());
    let kept = manager.spaces.workspace_by_id(&parent.id).await.unwrap();
    assert_eq!(kept.state, crate::state::WorkspaceState::Ready);
    assert!(kept.path.exists());
    assert_eq!(kept.children, [space(&child)]);
}

#[tokio::test]
async fn workspace_processes_list_their_subtree_with_their_own_workspace_first() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let parent = create("parent").await.unwrap();
    create("sibling").await.unwrap();
    // The child sorts before its parent by name.
    manager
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
    let names = |spaces: Vec<crate::model::Space>| {
        spaces
            .into_iter()
            .map(|space| space.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(
            manager
                .coordination
                .visible_spaces(
                    &*manager,
                    Caller::root(),
                    Need::ReadControlled(Reading::Only)
                )
                .await
                .unwrap()
        ),
        ["child", "parent", "sibling"]
    );
    let caller = crate::scope::Caller {
        space_id: parent.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    assert_eq!(
        names(
            manager
                .coordination
                .visible_spaces(&*manager, &caller, Need::ReadControlled(Reading::Only))
                .await
                .unwrap()
        ),
        ["parent", "child"]
    );
}

#[tokio::test]
async fn what_keeps_a_child_keeps_its_parent_from_idle_cleanup() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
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
    manager
        .spaces
        .acquire_hold(
            &*manager,
            &SpaceSelector::id(&child.id),
            "editor".into(),
            None,
            crate::model::HoldPlacer::User,
        )
        .await
        .unwrap();
    std::fs::write(child.path.join("draft.txt"), "draft").unwrap();
    assert_eq!(
        manager
            .spaces
            .cleanup_reason(&*manager, &crate::model::Space::from(parent.clone()))
            .await,
        CleanupReason::SpacesBelow
    );
    assert_eq!(
        manager
            .spaces
            .cleanup_reason(&*manager, &crate::model::Space::from(child.clone()))
            .await,
        CleanupReason::Held
    );
    let snapshot = manager.spaces.cleanup_snapshot(&*manager, &parent.id);
    assert_eq!(snapshot.await.unwrap(), None);
}

#[tokio::test]
async fn a_parent_must_be_a_space_of_the_same_repository() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let mut repos = Vec::new();
    for name in ["repo", "other"] {
        let checkout = repository(temp.path(), name);
        repos.push(
            manager
                .register_repository(checkout.to_str().unwrap().into(), None, None)
                .await
                .unwrap(),
        );
    }
    let foreign = manager
        .create_workspace(&repos[1].id, "foreign".into(), None, None, None)
        .await
        .unwrap();
    let ensured = manager
        .store
        .write(move |db| {
            crate::tree::ensure_parent(
                &db.state(),
                Some(&repos[0].id),
                &SpaceId::from("new"),
                &foreign.id,
            )
        })
        .await;
    assert!(ensured.is_err());
}

#[tokio::test]
async fn the_machine_s_own_work_takes_no_children() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let job = manager
        .create_workspace(&repo.id, "job".into(), None, None, None)
        .await
        .unwrap();
    let (repo, job) = (repo.id, job.id);
    let refused = manager
        .store
        .write(move |db| {
            shoal_store::test_support::seeds::parent(db, &job, &SpaceId::system())?;
            crate::tree::ensure_parent(&db.state(), Some(&repo), &SpaceId::from("new"), &job)
        })
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("starts no spaces"), "{refused}");
}

#[tokio::test]
async fn a_parent_reserved_for_removal_refuses_splits() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let _held = manager
        .spaces
        .reserve_lifecycle(&parent.id, crate::state::WorkspaceState::Removing)
        .await
        .unwrap();
    let split = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await;
    assert!(split.is_err());
    assert!(
        manager
            .spaces
            .workspace(&manager.named("child").await)
            .await
            .is_err()
    );
    assert!(
        manager
            .spaces
            .workspace_by_id(&parent.id)
            .await
            .unwrap()
            .children
            .is_empty()
    );
}

#[tokio::test]
async fn a_launch_reopens_only_its_recorded_workspace() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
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
    let opened = manager
        .spaces
        .reopen_workspace(&*manager, &SpaceSelector::id(&child.id))
        .await
        .unwrap();
    assert!(opened.reused && opened.workspace.id == child.id);
    // Removed during the handoff, the child is not created again from its
    // branch.
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&child.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(
        manager
            .spaces
            .reopen_workspace(&*manager, &SpaceSelector::id(&child.id))
            .await
            .is_err()
    );
    assert_eq!(manager.spaces.list_workspaces().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_removal_takes_only_the_children_it_was_confirmed_with() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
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
    let check = manager
        .spaces
        .check_manual_removal(&*manager, &SpaceSelector::id(&parent.id), false)
        .await
        .unwrap();
    assert_eq!(check.children, [space(&child)]);
    let confirmed = UnsavedWork::confirming(&check);
    // Splits after the confirmation, directly or below a confirmed child,
    // keep the whole tree.
    let late = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&child.id),
            "late".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&parent.id),
            confirmed.clone(),
            InspectionPolicy::GitOnly,
        )
        .await;
    assert!(removed.is_err());
    for workspace in [&parent, &child, &late] {
        assert!(
            manager
                .spaces
                .find_space(&workspace.id)
                .await
                .unwrap()
                .is_some()
        );
        assert!(workspace.path.exists());
    }
    // Confirmed again, the removal takes them all.
    let check = manager
        .spaces
        .check_manual_removal(&*manager, &SpaceSelector::id(&parent.id), false)
        .await
        .unwrap();
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&parent.id),
            UnsavedWork::confirming(&check),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(removed.children, ["late", "child"]);
}

#[tokio::test]
async fn a_workspace_keeps_the_parent_its_creation_recorded_on_another_machine() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "child".into(), None, None, None)
        .await
        .unwrap();
    // A parent this machine does not have, as a creation records one the
    // hub lists on another machine.
    let elsewhere = SpaceId::generate();
    let (id, parent) = (workspace.id.clone(), elsewhere.clone());
    (manager.store)
        .write(move |tx| crate::tree::set_parent(tx, &id, &crate::tree::Parent::by_id(parent)))
        .await
        .unwrap();
    (manager
        .spaces
        .assign_parent(&*manager, &workspace.id, elsewhere.clone()))
    .await
    .unwrap();
    let id = workspace.id.clone();
    let parent = (manager.store)
        .read(move |tx| crate::tree::parent_id(tx.state(), &id))
        .await
        .unwrap();
    assert_eq!(parent, elsewhere);
}

#[tokio::test]
async fn a_top_level_space_names_space_zero_as_its_parent() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "top".into(), None, None, None)
        .await
        .unwrap();
    let id = workspace.id.clone();
    let (linked, parent, ancestors) = (manager.store)
        .read(move |db| {
            let linked = crate::tree::parent_id(db.state(), &id)?;
            let ancestors = shoal_store::tree::ancestors(db.state(), &id);
            Ok((linked, crate::tree::parent(db, &id)?, ancestors))
        })
        .await
        .unwrap();
    assert_eq!(linked, SpaceId::root());
    assert_eq!(parent.as_ref().unwrap().id, linked);
    assert_eq!(ancestors, [parent.unwrap()]);
    assert!(manager.spaces.chats().await.unwrap().is_empty());
}

async fn repositories(manager: &Fixture, names: &[&str]) -> Vec<crate::model::Repository> {
    let mut repos = Vec::new();
    for name in names {
        repos.push(manager.repository(name).await);
    }
    repos
}

/// Its agent runs as the returned execution.
async fn outside(
    manager: &Fixture,
    name: &str,
    parent: Option<&SpaceId>,
) -> (crate::model::Space, shoal_ids::execution_ids::ExecutionId) {
    let chat = manager.chat(name, "orchestrate", None, parent).await;
    let agent = manager.run_agent(&chat.id).await;
    (chat, agent)
}

/// Its agent is working.
async fn worked(
    manager: &Fixture,
    repository: &crate::model::Repository,
    name: &str,
    parent: Option<&SpaceId>,
) -> Workspace {
    let workspace = manager
        .spaces
        .create_workspace_below(
            &**manager,
            repository.id.clone().into(),
            name.into(),
            None,
            Default::default(),
            shoal_ids::space_ids::SpaceId::or_root(parent),
        )
        .await
        .unwrap();
    manager.run_agent(&workspace.id).await;
    manager.report(&workspace.id, crate::state::AgentState::Working);
    workspace
}

#[tokio::test]
async fn a_chat_without_a_repository_keeps_its_temporary_directory_in_root_dir() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let (master, _agent) = outside(&manager, "master", None).await;
    assert_eq!(master.repository_id().cloned(), None);
    let tmp_dir = master.tmp_dir.clone().unwrap();
    assert!(tmp_dir.is_dir(), "{}", tmp_dir.display());
    let root_dir = manager.config.current().root_dir(&manager.paths).unwrap();
    assert_eq!(tmp_dir, root_dir.join(".tmp").join(&master.id));
    let listed = manager
        .spaces
        .find_space(&master.id)
        .await
        .unwrap()
        .unwrap();
    assert!(listed.worktree().is_none());
    assert_eq!(listed.tmp_dir, Some(tmp_dir.clone()));
    // A daemon with another state directory sharing root_dir neither lists
    // nor takes it.
    let other =
        shoal_core::tmp_dirs::Layout::outside_repositories(&root_dir, &temp.path().join("other"));
    assert_eq!(other.list().unwrap(), Vec::<String>::new());
    other.prepare(&SpaceId::from("another")).unwrap_err();
    manager.spaces.sweep_tmp_dirs(&*manager).await.unwrap();
    assert!(tmp_dir.is_dir(), "{}", tmp_dir.display());
    // A new root_dir leaves it where the chat started, as a repository
    // keeps its directory.
    let moved = std::fs::canonicalize(temp.path()).unwrap().join("moved");
    crate::stand_in::configure(&manager, &format!("[machine]\nroot_dir = {moved:?}\n")).await;
    let listed = manager
        .spaces
        .find_space(&master.id)
        .await
        .unwrap()
        .unwrap();
    assert!(listed.worktree().is_none());
    assert_eq!(listed.tmp_dir, Some(tmp_dir.clone()));
    assert_eq!(listed.workdir.root_dir(), Some(root_dir.as_path()));
    let directory = manager
        .spaces
        .chat_checkout_path(&*manager, &listed)
        .await
        .unwrap();
    assert_eq!(directory, root_dir);
    let space = listed;
    let space = (manager
        .spaces
        .space_ties(
            &*manager,
            &space,
            crate::space_processes::WorktreeTies::None,
        )
        .await)
        .unwrap();
    assert_eq!(space.directories, std::slice::from_ref(&tmp_dir));
    manager.spaces.sweep_tmp_dirs(&*manager).await.unwrap();
    assert!(tmp_dir.is_dir(), "{}", tmp_dir.display());
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&master.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!tmp_dir.exists(), "{}", tmp_dir.display());
}

#[tokio::test]
async fn a_chat_without_a_repository_takes_children_in_every_repository() {
    let manager = Fixture::new().await;
    let repos = repositories(&manager, &["repo", "other"]).await;
    let (master, _agent) = outside(&manager, "master", None).await;
    let first = worked(&manager, &repos[0], "first", Some(&master.id)).await;
    let second = worked(&manager, &repos[1], "second", Some(&master.id)).await;
    for workspace in [&first, &second] {
        let parent = manager
            .spaces
            .workspace_by_id(&workspace.id)
            .await
            .unwrap()
            .parent;
        assert_eq!(parent.map(|parent| parent.id), Some(master.id.clone()));
    }
    // A chat without a repository goes below another one.
    let (nested, _nested_agent) = outside(&manager, "nested", Some(&master.id)).await;
    assert_eq!(nested.parent.map(|parent| parent.id), Some(master.id));
    // Every other parent keeps its children in its repository.
    let foreign = manager
        .spaces
        .create_workspace_below(
            &*manager,
            repos[1].id.clone().into(),
            "foreign".into(),
            None,
            Default::default(),
            first.id.clone(),
        )
        .await;
    assert!(foreign.is_err());
    let below_workspace = crate::chats::NewSpaceRecord {
        pooled: None,
        priority: None,
        disposable: false,
        narrowing: Default::default(),
        name: "below".into(),
        agent: "claude".into(),
        mode: "orchestrate".into(),
        origin: None,
        parent: first.id.clone(),
    };
    let refused = manager
        .spaces
        .record_space_without_worktree(&*manager, None, below_workspace)
        .await;
    assert!(refused.is_err());
}

#[tokio::test]
async fn removing_a_chat_without_a_repository_removes_its_children_in_every_repository() {
    let manager = Fixture::new().await;
    let repos = repositories(&manager, &["repo", "other"]).await;
    let (master, agent) = outside(&manager, "master", None).await;
    let first = worked(&manager, &repos[0], "first", Some(&master.id)).await;
    let second = worked(&manager, &repos[1], "second", Some(&master.id)).await;
    manager.end_agent(&agent).await;
    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&master.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let mut children: Vec<_> = removed
        .children
        .iter()
        .map(shoal_protocol::space_names::SpaceName::as_str)
        .collect();
    children.sort_unstable();
    assert_eq!(children, ["first", "second"]);
    assert!(
        manager
            .spaces
            .find_space(&master.id)
            .await
            .unwrap()
            .is_none()
    );
    for workspace in [&first, &second] {
        let found = manager
            .spaces
            .find_space(&workspace.id)
            .await
            .unwrap()
            .and_then(|space| space.into_workspace().ok());
        assert!(found.is_none(), "{}", workspace.name);
    }
}

#[tokio::test]
async fn removing_a_workspace_removes_a_chat_below_it_and_what_is_below_that() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let root = manager
        .create_workspace(&repo.id, "root".into(), None, None, None)
        .await
        .unwrap();
    let chat = manager
        .chat("planning", "chat", Some(&repo), Some(&root.id))
        .await;
    let worker = worked(&manager, &repo, "worker", Some(&chat.id)).await;
    let check = manager
        .spaces
        .check_manual_removal(&*manager, &SpaceSelector::id(&root.id), false)
        .await
        .unwrap();
    let below: Vec<_> = check.children.iter().map(|space| &space.id).collect();
    assert_eq!(below, [&worker.id, &chat.id], "deepest first");

    let removed = manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&root.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert_eq!(removed.children, ["worker", "planning"]);
    for id in [&root.id, &chat.id, &worker.id] {
        let found = manager.spaces.find_space(id).await.unwrap();
        assert!(found.is_none(), "{id}");
    }
}

fn named(name: &str) -> SpaceRef {
    SpaceRef {
        id: SpaceId::generate(),
        name: name.into(),
        worktree: None,
    }
}

#[test]
fn a_parent_elsewhere_fills_in_only_a_parent_this_machine_does_not_name() {
    let (here, elsewhere) = (named("here"), named("elsewhere"));
    let mut parent = None;
    crate::tree::join_tree_elsewhere(
        &mut parent,
        &mut Vec::new(),
        (Some(elsewhere.clone()), vec![]),
    );
    assert_eq!(parent, Some(elsewhere.clone()));
    let mut parent = Some(here.clone());
    crate::tree::join_tree_elsewhere(&mut parent, &mut Vec::new(), (Some(elsewhere), vec![]));
    assert_eq!(parent, Some(here));
}

#[test]
fn children_elsewhere_join_those_here_by_name() {
    let mut children = vec![named("b"), named("d")];
    let elsewhere = vec![named("c"), named("a")];
    crate::tree::join_tree_elsewhere(&mut None, &mut children, (None, elsewhere));
    let names: Vec<_> = children.iter().map(|child| child.name.as_str()).collect();
    assert_eq!(names, ["a", "b", "c", "d"]);
}

#[tokio::test]
async fn another_machine_takes_a_parent_here_only_once_the_hub_lists_it() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let refused = (manager.spaces)
        .parent_listed(&*manager, &parent.id)
        .await
        .unwrap_err();
    let refused = format!("{refused:#}");
    assert!(refused.contains("has not listed the parent"), "{refused}");
    // A parent another machine runs is that machine's to report.
    let elsewhere = SpaceId::generate();
    (manager.spaces)
        .parent_listed(&*manager, &elsewhere)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_link_keeps_what_the_hub_lists_of_a_parent_only_while_it_runs_elsewhere() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut created = Vec::new();
    for name in ["child", "here"] {
        let workspace = (manager.create_workspace(&repo.id, name.into(), None, None, None))
            .await
            .unwrap();
        created.push(workspace.id);
    }
    let [child, here] = <[SpaceId; 2]>::try_from(created).unwrap();
    let listed = shoal_store::parent_records::ListedParent {
        name: "Plan the release".parse().unwrap(),
        worktree: None,
    };
    let below = |id: SpaceId| crate::tree::Parent {
        id,
        elsewhere: Some(listed.clone()),
    };
    let mut kept = Vec::new();
    for parent in [below(SpaceId::from("away")), below(here)] {
        let id = child.clone();
        let link = (manager.store)
            .write(move |tx| {
                crate::tree::set_parent(tx, &id, &parent)?;
                Ok(shoal_store::parent_records::link(&tx.state(), &id).cloned())
            })
            .await
            .unwrap();
        kept.push(link.and_then(|link| link.elsewhere));
    }
    assert_eq!(kept, [Some(listed), None]);
}

#[tokio::test]
async fn restore_keeps_the_child_removed_while_its_parent_moves() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let parent = manager.chat("lead", "chat", Some(&repo), None).await;
    let child = manager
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
    let selector = SpaceSelector::id(&child.id);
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
    manager
        .store
        .write(move |tx| crate::spaces::export::records::tests::moving(tx, &parent.id))
        .await
        .unwrap();

    let error = manager.restore_workspace(&selector).await.unwrap_err();
    assert!(format!("{error:#}").contains("a move holds"), "{error:#}");
    manager.spaces.removed_space(&selector).await.unwrap();
}
