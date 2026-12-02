use shoal_forge_types::items::link::LinkKind;
use shoal_store::Store;

use super::*;
use crate::stand_in::{StandInRecords, ready_marks::Unmarked, record, service_over};

const ISSUE: &str = "https://forge.example/team/repo/issues/7";

/// The links' service over a temporary store with a workspace, and the
/// workspace's ID.
async fn workspace(root: &tempfile::TempDir) -> (Store, Arc<Links>, SpaceId) {
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let workspace =
        shoal_protocol::test_support::workspace("workspace", "repo", "fix", root.path());
    record(&store, &workspace).await;
    // Unlinking forgets the ready marks the space holds on the issue.
    let records = StandInRecords {
        ready_marks: Box::new(Unmarked),
        ..StandInRecords::default()
    };
    let links = service_over(root.path(), store.clone(), "", records);
    (store, links, workspace.id)
}

fn issue() -> ItemRef {
    ItemRef::parse_kind(LinkKind::Issue, ISSUE).unwrap()
}

#[tokio::test]
async fn unlinking_an_issue_wakes_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, id) = workspace(&root).await;
    let follow_ups = store
        .write(move |tx| {
            let assignment = Assignment::sole(Actor::User);
            links.assign(tx, &id, &issue(), (&assignment, &HashSet::new()))?;
            let (_, follow_ups) = links.unlink(tx, &id, None)?;
            Ok(follow_ups)
        })
        .await
        .unwrap();
    assert_eq!(follow_ups, FollowUps::wake(Wake::Cleanup));
}
