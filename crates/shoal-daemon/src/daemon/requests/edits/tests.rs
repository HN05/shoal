use crate::daemon::test_support::{
    manager,
    readers::{NARROW, READING, allowed, workspace_beside_readers},
};
use crate::protocol::{EditFilter, EditMethod};
use shoal_protocol::space_names::SpaceSelector;

/// A caller reads the changes of a workspace outside its subtree as its
/// `read_any_space` permission allows, and claims none of them.
#[tokio::test]
async fn a_caller_reads_the_edits_of_a_workspace_it_reads_and_claims_none() {
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let filter = || EditFilter {
        space: Some(SpaceSelector::id(&top.id)),
        ..EditFilter::default()
    };
    let list = || EditMethod::ListEdits { filter: filter() };
    let diffs = || EditMethod::EditDiffs { filter: filter() };
    let claim = EditMethod::ClaimEdits {
        space: Some(SpaceSelector::id(&top.id)),
        edits: Vec::new(),
        thread: None,
    };
    assert!(allowed(&manager, READING, list()).await);
    assert!(allowed(&manager, READING, diffs()).await);
    assert!(!allowed(&manager, NARROW, list()).await);
    assert!(!allowed(&manager, NARROW, diffs()).await);
    assert!(!allowed(&manager, READING, claim).await);
}
