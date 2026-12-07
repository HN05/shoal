use shoal_forge_types::items::link::LinkKind;
use shoal_store::{Store, test_support::seeds};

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
            drop(links.assign(tx, &id, &issue(), (&assignment, &HashSet::new()))?);
            let (_, follow_ups) = links.unlink(tx, &id, None)?;
            Ok(follow_ups)
        })
        .await
        .unwrap();
    assert_eq!(follow_ups, FollowUps::wake(Wake::Cleanup));
}

#[tokio::test]
async fn assigning_an_issue_starts_its_watch() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, id) = workspace(&root).await;
    let owned = id.clone();
    let follow_ups = store
        .write(move |tx| {
            let assignment = Assignment::sole(Actor::User);
            let (_, follow_ups) =
                links.assign(tx, &owned, &issue(), (&assignment, &HashSet::new()))?;
            Ok(follow_ups)
        })
        .await
        .unwrap();
    let started = FollowUp::StartWatches(id, vec![issue()]);
    assert_eq!(follow_ups, FollowUps::call(started));
}

#[tokio::test]
async fn sharing_an_issue_another_space_works_tells_both_sides() {
    let root = tempfile::tempdir().unwrap();
    let (store, links, first) = workspace(&root).await;
    let second = SpaceId::from("second");
    let (claimer, other) = (second.clone(), first.clone());
    let (follow_ups, worker) = store
        .write(move |tx| {
            seeds::ready_workspace(tx, "repo", claimer.as_str(), "second")?;
            let sole = Assignment::sole(Actor::User);
            drop(links.assign(tx, &other, &issue(), (&sole, &HashSet::new()))?);
            let shared = Assignment {
                sharing: Sharing::Asked(Claim::Shared),
                ..Assignment::sole(Actor::User)
            };
            let (_, follow_ups) =
                links.assign(tx, &claimer, &issue(), (&shared, &HashSet::new()))?;
            Ok((follow_ups, workers::space_worker(&tx.read(), &other)?))
        })
        .await
        .unwrap();
    let overlap = Overlap {
        id: second.clone(),
        url: issue(),
        others: vec![worker],
        sharing: Sharing::Asked(Claim::Shared),
    };
    let expected = FollowUps::call(FollowUp::StartWatches(second, vec![issue()]))
        .then(FollowUp::TellOverlaps(overlap));
    assert_eq!(follow_ups, expected);
}
