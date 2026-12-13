use shoal_ids::member_ids::MemberId;
use shoal_protocol::time::UnixTime;

use super::*;
use crate::{
    stand_in::{StandInRecords, service_over},
    wait::sharing::follow,
};

#[tokio::test]
async fn a_linked_item_whose_forge_cannot_be_found_shares_its_failure() {
    let root = tempfile::tempdir().unwrap();
    let store = shoal_store::test_support::unsynced_store_with(
        root.path().join("state.db"),
        crate::migrations::TESTED,
    )
    .await
    .unwrap();
    let links = service_over(root.path(), store, "", StandInRecords::default());
    links.shared_polls.join(MemberId::from("a".to_owned()));
    // Nothing listens on port 1, so no forge answers for the host.
    let item: ItemRef = "http://127.0.0.1:1/team/repo/issues/3".parse().unwrap();

    let read = links
        .polled_item_activity(&item.clone().into(), &Previous::default())
        .await;
    assert!(read.is_err(), "{read:?}");
    let shared = links.shared_polls.item(&follow(&item), UnixTime::now());
    let failure = shared.and_then(|item| item.reads.failure);
    assert!(failure.is_some_and(|failure| !failure.errors.is_empty()));
}
