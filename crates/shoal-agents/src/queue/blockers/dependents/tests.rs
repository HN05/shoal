use std::collections::HashSet;

use shoal_daemon_base::callers::Caller;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::progress::Blocker;
use shoal_store::kinds::Kind;
use shoal_store::space_records::SpaceKind;
use shoal_store::watches::Changes;
use shoal_store::{Key, Store};

use super::interests;
use crate::model::{QueueEntry, QueueRequest, Workspace};
use crate::queue::tests::{launch_in, limit_globally};
use crate::stand_in::Fixture;

/// A workspace under a UUID, which a blocker's selector takes.
async fn workspace(fixture: &Fixture, name: &str) -> Workspace {
    let repository = fixture.repository().await;
    let id = SpaceId::generate();
    fixture
        .workspace_with_id(&repository, id.as_str(), name)
        .await
}

/// Queue the launch of an agent in `workspace` that waits for `space`.
async fn waiting_for(fixture: &Fixture, workspace: &Workspace, space: &Workspace) -> QueueEntry {
    let request = QueueRequest {
        blockers: vec![Blocker::Space(space.id.to_string())],
        ..launch_in(workspace, false)
    };
    let admission = fixture.agents.queue_add(&*fixture.daemon, request).await;
    admission.unwrap().entry.unwrap()
}

fn spaces(workspaces: &[&Workspace]) -> Option<Changes> {
    let keys: HashSet<_> = (workspaces.iter())
        .map(|workspace| (SpaceKind::NAME, Key::new(workspace.id.as_str())))
        .collect();
    Some(Changes::Keys(keys))
}

struct Waiting {
    first: Workspace,
    first_blocker: Workspace,
    first_entry: QueueEntry,
}

/// Two launches, each waiting for a space of its own.
async fn two_waiting(fixture: &Fixture) -> Waiting {
    limit_globally(fixture, 10);
    let first_blocker = workspace(fixture, "first-blocker").await;
    let second_blocker = workspace(fixture, "second-blocker").await;
    let first = workspace(fixture, "first").await;
    let second = workspace(fixture, "second").await;
    let first_entry = waiting_for(fixture, &first, &first_blocker).await;
    waiting_for(fixture, &second, &second_blocker).await;
    Waiting {
        first,
        first_blocker,
        first_entry,
    }
}

fn watch(store: &Store) -> shoal_store::watches::Watch {
    store.watch_records(interests())
}

#[tokio::test]
async fn a_blocker_s_removal_reaches_only_the_launch_waiting_for_it() {
    let fixture = Fixture::new().await;
    let waiting = two_waiting(&fixture).await;
    let mut watch = watch(&fixture.agents.store);

    fixture.remove(&waiting.first_blocker.id).await;

    assert_eq!(watch.drain(), spaces(&[&waiting.first]));
}

#[tokio::test]
async fn a_cancelled_launch_reaches_its_own_space() {
    let fixture = Fixture::new().await;
    let waiting = two_waiting(&fixture).await;
    let mut watch = watch(&fixture.agents.store);

    (fixture.agents)
        .queue_remove(
            &*fixture.daemon,
            waiting.first_entry.id.as_str(),
            Caller::root(),
        )
        .await
        .unwrap();

    assert_eq!(watch.drain(), spaces(&[&waiting.first]));
}
