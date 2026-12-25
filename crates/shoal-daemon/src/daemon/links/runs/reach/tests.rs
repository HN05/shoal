use crate::daemon::scope::Access;
use shoal_links::runs::reach::branch_in_reach;

use crate::daemon::{
    scope::Caller,
    test_support::{chat, manager, repository, workspace_below},
};

/// A scope reaches the runs of the default branch and of the branches of
/// the workspaces it reaches; an `orchestrate` chat's reaches every workspace's.
#[tokio::test]
async fn a_scope_reaches_the_default_branch_and_its_workspaces_branches() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let worker = create("worker").await.unwrap();
    let other = create("other").await.unwrap();
    let child = workspace_below(&manager, &repo, "child", &worker.id, None).await;
    let master = chat(&manager, "master", "orchestrate", None, None).await;
    let branch = |workspace: &crate::model::Workspace| workspace.branch().cloned().unwrap();
    let (child, other) = (branch(&child), branch(&other));
    let reaches = async |space: &shoal_ids::space_ids::SpaceId, branch: &str| {
        let caller = Caller {
            space_id: space.clone(),
            execution: None,
            granted: None,
            access: Access::Full,
            vouched: None,
            device: None,
        };
        branch_in_reach(&*manager, &caller, &repo.id, branch)
            .await
            .unwrap()
    };

    assert!(reaches(&worker.id, child.as_str()).await);
    assert!(reaches(&worker.id, "main").await);
    assert!(!reaches(&worker.id, other.as_str()).await);
    assert!(reaches(&master.id, other.as_str()).await);
}

/// An approval of the command that let it reach a workspace outside its
/// scope reaches that workspace's branch, and no other's.
#[tokio::test]
async fn a_granted_reach_reaches_the_granted_workspace_s_branch() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let worker = create("worker").await.unwrap();
    let granted = create("granted").await.unwrap();
    let other = create("other").await.unwrap();
    let caller = Caller {
        space_id: worker.id.clone(),
        execution: None,
        granted: Some(shoal_protocol::approvals::Grant {
            key: None,
            control: vec![granted.id.clone()],
            read: Vec::new(),
            ..Default::default()
        }),
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let reaches = async |workspace: &crate::model::Workspace| {
        let branch = workspace.branch().cloned().unwrap();
        (branch_in_reach(&*manager, &caller, &repo.id, branch.as_str()))
            .await
            .unwrap()
    };
    assert!(reaches(&granted).await);
    assert!(!reaches(&other).await);
}

#[tokio::test]
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "the hub answers only the directory"
)]
async fn a_scope_reaches_the_branches_of_its_workspaces_on_other_machines() {
    use shoal_hub::test_support::join_stand_in;
    use shoal_protocol::hub::{
        directory::{Directory, Listed},
        link::{Call, Reply},
    };

    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let url = "https://example.org/team/app.git";
    let git = |args: &[&str]| crate::test_support::git(&checkout, args);
    git(&["remote", "add", "origin", url]);
    // The cached remote HEAD names the default branch without a fetch.
    git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let coordinator = chat(&manager, "coordinator", "chat", Some(&repo), None).await;
    let on_fedora = |id: &str, parent: &shoal_ids::space_ids::SpaceId, branch: &str| {
        let listed = serde_json::json!({
            "machine": "fedora", "id": id, "number": 27, "name": id, "status": "working",
            "parent": parent, "reported_at": 0,
            "worktree": {"branch": branch},
            "repository": {"origin": shoal_protocol::repository::OriginKey::of(url), "name": "app"},
        });
        serde_json::from_value::<Listed>(listed).unwrap()
    };
    let root = shoal_ids::space_ids::SpaceId::root();
    let directory = Directory {
        spaces: vec![
            on_fedora("child", &coordinator.id, "child-branch"),
            on_fedora("apart", &root, "apart-branch"),
        ],
        ..Default::default()
    };
    let answer = move |call| match call {
        Call::Repositories | Call::Directory => Reply::Directory(directory.clone()),
        _ => Reply::Left,
    };
    let _link = join_stand_in(&manager.hub, "laptop", answer).await;
    let caller = Caller {
        space_id: coordinator.id.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    let reaches = async |branch: &str| {
        (branch_in_reach(&*manager, &caller, &repo.id, branch))
            .await
            .unwrap()
    };

    assert!(reaches("child-branch").await);
    assert!(!reaches("apart-branch").await);
}
