use crate::daemon::scope::Access;
use serde_json::json;
use shoal_protocol::progress::Blocker;

use crate::config::permissions::{Acting, PermissionsConfig};
use crate::daemon::{
    Manager,
    scope::Caller,
    test_support::{chat, given_chat, manager, repository, workspace_below},
};
use crate::model::{QueueRequest, Repository, Workspace};
use crate::state::{QueueKind, QueueState};
use shoal_agents::queue::store::seeds;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};

fn caller(space: &SpaceId) -> Caller {
    Caller {
        space_id: space.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
    }
}

/// Queue the launch of an agent in `workspace` until the space `blocker`
/// is done.
async fn launch(manager: &Manager, workspace: &Workspace, blocker: &SpaceId) {
    let request = QueueRequest {
        blockers: vec![Blocker::Space(blocker.to_string())],
        ..crate::daemon::agent_service::tests::queue::launch_in(workspace, false)
    };
    manager.agents.queue_add(manager, request).await.unwrap();
}

/// Record the CI job `name` for the run of the spaces `for_spaces` as
/// starting, which the queue does not link again through its run's forge.
async fn job(manager: &Manager, repository: &Repository, name: &str, for_spaces: &[&SpaceId]) {
    let job = json!({
        "job": { "handle": name, "id": 1, "run": 2, "name": name, "labels": ["shoal"] },
        "run": {
            "url": "https://forge.example/team/repo/actions/runs/2",
            "workflow": null,
            "commit": "abc",
            "trigger": "other",
            "reference": null,
        },
        "space_ids": for_spaces,
    });
    let entry = seeds::QueueEntry {
        repository: Some(repository.id.clone()),
        name: name.to_owned(),
        job: Some(serde_json::from_value(job).unwrap()),
        ..seeds::QueueEntry::new(
            QueueEntryId::generate().as_str(),
            QueueKind::Job,
            QueueState::Starting,
        )
    };
    (manager.store)
        .write(move |db| seeds::queue_entry(db, &entry))
        .await
        .unwrap();
}

async fn reached(manager: &Manager, caller: &Caller) -> Vec<String> {
    let entries = manager
        .coordination
        .reachable_queue(manager, caller)
        .await
        .unwrap();
    let mut names: Vec<String> = entries.into_iter().map(|entry| entry.name.into()).collect();
    names.sort();
    names
}

/// A scope reaches a launch through its workspace and a CI job, which has
/// no space of its own, through its run's spaces. A scope whose `any_space`
/// is `direct`, as an `orchestrate` chat's is, reaches every entry, those of
/// top-level workspaces and default-branch jobs among them.
#[tokio::test]
async fn a_scope_reaches_jobs_and_launches_through_their_spaces() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let worker = (manager.create_workspace(&repo.id, "worker".into(), None, None, None))
        .await
        .unwrap();
    let child = workspace_below(&manager, &repo, "child", &worker.id, None).await;
    let master = chat(&manager, "master", "orchestrate", None, None).await;
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    let below = workspace_below(&manager, &repo, "below", &child.id, None).await;
    launch(&manager, &top, &worker.id).await;
    launch(&manager, &below, &worker.id).await;
    job(&manager, &repo, "ci-child", &[&child.id]).await;
    job(&manager, &repo, "ci-main", &[]).await;
    assert_eq!(
        reached(&manager, &caller(&worker.id)).await,
        ["below", "ci-child"]
    );
    assert_eq!(
        reached(&manager, &caller(&master.id)).await,
        ["below", "ci-child", "ci-main", "top"]
    );
}

/// A scoped stop of every space takes the spaces its scope reaches but its
/// own.
#[tokio::test]
async fn a_scope_stops_every_space_it_reaches_but_its_own() {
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
    let mut spaces = Vec::new();
    for id in [&worker.id, &other.id, &child.id, &master.id] {
        spaces.push(manager.spaces.space_by_id(id).await.unwrap());
    }
    let stopped = async |caller: &Caller| {
        let below = manager
            .coordination
            .spaces_below(&*manager, caller, spaces.clone())
            .await;
        let mut names: Vec<String> = (below.unwrap().iter())
            .map(|space| space.name.to_string())
            .collect();
        names.sort();
        names
    };
    assert_eq!(stopped(&caller(&worker.id)).await, ["child"]);
    assert_eq!(
        stopped(&caller(&master.id)).await,
        ["child", "other", "worker"]
    );
}

/// The permissions that give `any_space` the value `value`.
fn any_space(value: Acting) -> PermissionsConfig {
    PermissionsConfig {
        any_space: Some(value),
        ..PermissionsConfig::default()
    }
}

/// A scope reaches beyond its subtree as its `any_space` permission says,
/// whether its chat has a repository or not.
#[tokio::test]
async fn any_space_decides_whether_a_scope_reaches_beyond_its_subtree() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    let lead = chat(&manager, "lead", "chat", Some(&repo), None).await;
    let child = workspace_below(&manager, &repo, "child", &lead.id, None).await;
    let given = any_space(Acting::Direct);
    let reaching = given_chat(&manager, "reaching", "chat", Some(&repo), None, given).await;
    let given = any_space(Acting::Deny);
    let master = given_chat(&manager, "master", "orchestrate", None, None, given).await;
    let reaches = async |space: &SpaceId, target: &SpaceId| {
        (manager
            .coordination
            .reaches(&*manager, &caller(space), target))
        .await
        .unwrap()
    };
    assert!(reaches(&lead.id, &child.id).await);
    assert!(!reaches(&lead.id, &top.id).await);
    assert!(reaches(&reaching.id, &top.id).await);
    // A chat without a repository reaches no further than its permission.
    assert!(!reaches(&master.id, &top.id).await);
}
