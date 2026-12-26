use std::sync::{Arc, Mutex};

use crate::model::Workspace;
use crate::process::identity::{self, Identity};
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::stand_in::{CONFIG, Detached, Fixture, queue, repository};
use shoal_protocol::space_names::SpaceSelector;

use super::Selection;

/// A workspace whose handed runs have the runners the returned list holds.
async fn with_runners() -> (Fixture, Workspace, Arc<Mutex<Vec<Identity>>>) {
    let runners = Arc::new(Mutex::new(Vec::new()));
    let supplied = runners.clone();
    let manager = Fixture::supplying(CONFIG, move |supply| {
        supply.alone();
        let runners = supplied.clone();
        supply.queue = Box::new(queue::Empty {
            runners,
            ..Default::default()
        });
    })
    .await;
    let path = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "runs".into(), None, None, None)
        .await
        .unwrap();
    (manager, workspace, runners)
}

/// A process that left its parent behind in `workspace`, as a runner does
/// once the daemon that started it exits.
async fn detached(manager: &Fixture, workspace: &Workspace, name: &str) -> Detached {
    Detached::start(&workspace.path, &manager.root.path().join(name)).await
}

fn leftover_pids(manager: &Fixture, workspace: &Workspace) -> Vec<u32> {
    let (_, listed) = manager.spaces.leftovers.of(&workspace.id);
    listed.iter().map(|leftover| leftover.pid).collect()
}

#[tokio::test]
async fn the_runner_of_a_run_that_has_not_ended_is_no_leftover() {
    let (manager, workspace, runners) = with_runners().await;
    let runner = detached(&manager, &workspace, "runner").await;
    let other = detached(&manager, &workspace, "other").await;
    runners.lock().unwrap().push(runner.shell.clone());

    manager.spaces.find_leftovers(&*manager).await.unwrap();

    let found = leftover_pids(&manager, &workspace);
    assert!(!found.contains(&runner.shell.pid), "{found:?}");
    // What the runner started belongs to its run too.
    assert!(!found.contains(&runner.child.pid), "{found:?}");
    assert!(found.contains(&other.shell.pid), "{found:?}");
}

#[tokio::test]
async fn a_stop_of_leftovers_leaves_the_runners_alone() {
    let (manager, workspace, runners) = with_runners().await;
    let runner = detached(&manager, &workspace, "runner").await;
    let other = detached(&manager, &workspace, "other").await;
    runners.lock().unwrap().push(runner.shell.clone());

    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .stop_space_processes(&*manager, &selector, Selection::Leftovers, None)
        .await
        .unwrap();

    assert!(identity::alive(&runner.shell).unwrap());
    assert!(identity::alive(&runner.child).unwrap());
    assert!(!identity::alive(&other.shell).unwrap());
    assert!(!identity::alive(&other.child).unwrap());
    runners.lock().unwrap().clear();
}

#[tokio::test]
async fn removal_stops_the_runners_of_its_space() {
    let (manager, workspace, runners) = with_runners().await;
    let runner = detached(&manager, &workspace, "runner").await;
    runners.lock().unwrap().push(runner.shell.clone());

    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces)
        .remove_selected(
            &*manager,
            &selector,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();

    assert!(!identity::alive(&runner.shell).unwrap());
    assert!(!identity::alive(&runner.child).unwrap());
}
