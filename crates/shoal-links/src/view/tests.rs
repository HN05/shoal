use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    model::SelectedItem,
    protocol::{ItemContext, RepoTarget},
    space_names::SpaceSelector,
};
use shoal_store::test_support::seeds;

use super::viewing_space;
use crate::stand_in::{StandIn, service};

const ISSUE: &str = "https://git.example.com/team/repo/issues/7";

/// The other workers of issue 7 that a view sees from the space `viewer`,
/// or from no space, where `child`, below `viewer`, works the issue.
async fn seen_from(from_viewer: bool) -> Vec<String> {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store(root.path().join("state.db"))
        .await
        .unwrap();
    let viewer = (store.write(|db| {
        let viewer = seeds::ready_workspace(db, "repo", "viewer", "viewer")?;
        let child = seeds::ready_workspace(db, "repo", "child", "child")?;
        seeds::parent(db, &child.id, &viewer.id)?;
        db.execute(
            "INSERT INTO space_issue(space_id,url) VALUES ('child',?1)",
            [ISSUE],
        )?;
        Ok(viewer)
    }))
    .await
    .unwrap();
    let links = service(root.path(), store, "");
    let id: SpaceId = viewer.id.clone();
    let daemon = StandIn {
        workspaces: vec![viewer],
        ..StandIn::default()
    };
    let context = from_viewer.then(|| ItemContext::space(SpaceSelector::id(&id)));
    let target = RepoTarget {
        context,
        repository: None,
    };
    let items = [SelectedItem {
        url: ISSUE.parse::<ItemRef>().unwrap(),
        relations: Vec::new(),
    }];

    let viewer = viewing_space(&daemon, &target).await.unwrap();
    let viewed = links.viewed_workers(&daemon, viewer.as_ref(), &items).await;

    (viewed.unwrap().into_iter())
        .flat_map(|issue| issue.workers)
        .map(|worker| worker.id.to_string())
        .collect()
}

#[tokio::test]
async fn a_view_from_a_space_never_counts_a_space_below_it() {
    assert!(seen_from(true).await.is_empty());
}

#[tokio::test]
async fn a_view_from_no_space_counts_every_worker() {
    assert_eq!(seen_from(false).await, ["child"]);
}
