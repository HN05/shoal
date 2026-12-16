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

/// Only a machine's daemon hands this machine a retired copy's work: an
/// agent, whatever machine relays its request, adds no checkpoint to a
/// workspace.
#[tokio::test]
async fn an_agent_hands_no_retired_work_to_a_workspace() {
    let (temp, manager) = manager().await;
    let top = workspace_beside_readers(&manager, temp.path()).await;
    let head = shoal_refs::CommitId::from("0123456789abcdef0123456789abcdef01234567");
    let receive = RecoveryMethod::ReceiveCheckpoint {
        workspace: SpaceSelector::id(&top.id),
        from: "laptop".to_owned(),
        sent: shoal_protocol::model::SentCheckpoint {
            branch: None,
            head: head.clone(),
            commit: head,
            files_omitted: false,
            prerequisite: None,
            bundled: false,
        },
    };
    let refused = refusal(&manager, READING, receive).await.unwrap();
    assert!(refused.contains("only a machine"), "{refused}");
}
