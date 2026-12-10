use crate::daemon::test_support::{
    manager,
    readers::{NARROW, READING, allowed, workspace_beside_readers},
};
use crate::forge::items::reference::ItemInput;
use crate::protocol::{DiffMethod, ItemContext};
use shoal_protocol::space_names::SpaceSelector;

/// A caller reads the diff and the conflicts of a workspace outside its
/// subtree as its `read_any_space` permission allows.
#[tokio::test]
async fn a_caller_reads_the_diff_and_conflicts_of_a_workspace_it_reads() {
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let workspace = || SpaceSelector::id(&top.id);
    let base = || DiffMethod::DiffBase {
        workspace: workspace(),
    };
    let conflicts = || DiffMethod::Conflicts {
        workspace: workspace(),
        target: None,
    };
    let diff = || DiffMethod::Diff {
        workspace: workspace(),
        display: Default::default(),
    };
    assert!(allowed(&manager, READING, base()).await);
    assert!(allowed(&manager, READING, conflicts()).await);
    assert!(allowed(&manager, READING, diff()).await);
    assert!(!allowed(&manager, NARROW, base()).await);
    assert!(!allowed(&manager, NARROW, conflicts()).await);
    assert!(!allowed(&manager, NARROW, diff()).await);
}

/// A PR's diff is read in the context of a space, as the space's other
/// forge reads are.
#[tokio::test]
async fn a_caller_reads_a_pr_s_diff_in_the_context_of_a_space_it_reads() {
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let pull_diff = || DiffMethod::PullDiff {
        target: ItemContext::space(SpaceSelector::id(&top.id)).into(),
        item: Some(ItemInput::Number(12)),
    };
    assert!(allowed(&manager, READING, pull_diff()).await);
    assert!(!allowed(&manager, NARROW, pull_diff()).await);
}
