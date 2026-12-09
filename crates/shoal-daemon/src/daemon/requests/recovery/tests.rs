use crate::daemon::test_support::{
    manager,
    readers::{NARROW, READING, allowed, refusal, workspace_beside_readers},
};
use crate::protocol::RecoveryMethod;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_protocol::space_names::SpaceSelector;

/// A caller lists the checkpoints of a workspace it reads, and takes or
/// restores none there without controlling it.
#[tokio::test]
async fn a_caller_lists_the_checkpoints_of_a_workspace_it_reads_and_restores_none() {
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let checkpoints = || RecoveryMethod::Checkpoints {
        workspace: SpaceSelector::id(&top.id),
        after: None,
    };
    let restore = RecoveryMethod::RestoreCheckpoint {
        workspace: SpaceSelector::id(&top.id),
        checkpoint: CheckpointNumber::new(1),
    };
    assert!(allowed(&manager, READING, checkpoints()).await);
    assert!(!allowed(&manager, NARROW, checkpoints()).await);
    let refused = refusal(&manager, READING, restore).await.unwrap();
    assert!(refused.contains("the user coordinates it"), "{refused}");
}
