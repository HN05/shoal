use crate::daemon::test_support::{
    manager,
    readers::{NARROW, READING, allowed, workspace_beside_readers},
};
use crate::protocol::DiffMethod;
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
