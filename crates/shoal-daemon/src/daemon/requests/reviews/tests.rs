use crate::daemon::test_support::{
    manager,
    readers::{NARROW, READING, allowed, workspace_beside_readers},
};
use crate::protocol::ReviewMethod;
use shoal_protocol::space_names::SpaceSelector;

/// A caller lists and views the reviews of a workspace outside its subtree
/// as its `read_any_space` permission allows, and cancels none there.
#[tokio::test]
async fn a_caller_reads_the_reviews_of_every_space_it_reads_and_cancels_none() {
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let workspace = || Some(SpaceSelector::id(&top.id));
    let list = || ReviewMethod::ListReviews {
        workspace: workspace(),
        repository: None,
    };
    let show = || ReviewMethod::ShowReview {
        workspace: workspace(),
        number: None,
    };
    assert!(allowed(&manager, READING, list()).await);
    assert!(allowed(&manager, READING, show()).await);
    assert!(!allowed(&manager, NARROW, list()).await);
    assert!(!allowed(&manager, NARROW, show()).await);
    let cancel = ReviewMethod::CancelReview {
        workspace: workspace(),
        number: None,
        here: false,
    };
    assert!(!allowed(&manager, READING, cancel).await);
}
