use shoal_daemon_base::callers::Caller;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    model::SelectedItem,
    protocol::{ItemContext, RepoTarget},
    space_names::SpaceSelector,
};
use shoal_store::test_support::seeds;

use super::viewing_space;
use crate::stand_in::{StandIn, service};

const ISSUE: &str = "https://git.example.com/team/repo/issues/7";

/// Where a view comes from.
#[derive(Clone, Copy)]
enum From {
    /// A request naming the space `viewer` as its context.
    Context,
    /// A process of `viewer` that reads in a registered checkout, as a chat
    /// without a repository of its own does.
    Caller,
    /// The user, outside any space.
    User,
}

/// The other workers of issue 7 that a view sees `from` where, where
/// `child`, below `viewer`, works the issue.
async fn seen_from(from: From) -> Vec<String> {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let viewer = (store.write(|db| {
        let viewer = seeds::ready_workspace(db, "repo", "viewer", "viewer")?;
        let child = seeds::ready_workspace(db, "repo", "child", "child")?;
        seeds::parent(db, &child.id, &viewer.id)?;
        crate::issue::details::link(db, &SpaceId::from("child"), ISSUE);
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
    let context = match from {
        From::Context => Some(ItemContext::space(SpaceSelector::id(&id))),
        From::Caller => Some(ItemContext::Checkout(RepositoryId::from("repo".to_owned()))),
        From::User => None,
    };
    let caller = match from {
        From::Caller => Caller::of_space(id.clone()),
        From::Context | From::User => Caller::root().clone(),
    };
    let target = RepoTarget {
        context,
        repository: None,
    };
    let items = [SelectedItem {
        url: ISSUE.parse::<ItemRef>().unwrap(),
        relations: Vec::new(),
    }];

    let viewer = viewing_space(&daemon, &target, &caller).await.unwrap();
    let viewed = links.viewed_workers(&daemon, viewer.as_ref(), &items).await;

    (viewed.unwrap().into_iter())
        .flat_map(|issue| issue.workers)
        .map(|worker| worker.id.to_string())
        .collect()
}

#[tokio::test]
async fn a_view_from_a_space_never_counts_a_space_below_it() {
    assert!(seen_from(From::Context).await.is_empty());
}

#[tokio::test]
async fn a_view_a_space_reads_in_a_registered_checkout_never_counts_a_space_below_it() {
    assert!(seen_from(From::Caller).await.is_empty());
}

#[tokio::test]
async fn a_view_from_no_space_counts_every_worker() {
    assert_eq!(seen_from(From::User).await, ["child"]);
}

#[tokio::test]
async fn a_view_of_nothing_needs_no_forge_behind_a_local_origin() {
    use shoal_core::test_support::git;
    use shoal_daemon_base::callers::Caller;
    use shoal_forge_types::items::link::Selection;
    use shoal_protocol::{protocol::ItemContext, space_names::SpaceSelector};

    use crate::stand_in::fixture::Fixture;

    let mut fixture = Fixture::new("").await;
    let bare = fixture.root.path().join("origin.git");
    git(
        fixture.root.path(),
        &["init", "--bare", bare.to_str().unwrap()],
    );
    fixture.origin(bare.to_str().unwrap());
    let workspace = fixture.workspace("workspace", "local").await;
    let target = ItemContext::space(SpaceSelector::id(&workspace.id)).into();
    let all = Selection::default();
    let viewed = (fixture.links).view_items(&fixture.daemon, &target, &all, false, Caller::root());
    assert!(viewed.await.unwrap().items.is_empty());
}
