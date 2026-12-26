use super::{connected_agent, create, limit_globally, manager, publish_recovery, register};
use crate::{
    daemon::{
        agent_queue::Grant,
        links::wait::test_support::{item_url, poll_watched, relate_pr},
        overload::Pressure,
    },
    forge::updates::{SnapshotState, UpdateKind},
    state::AgentState,
};
use shoal_core::test_support::stalls::guard;
use shoal_forge::updates::Snapshot;
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn a_related_merge_pending_at_a_memory_stop_reaches_the_first_restored_turn() {
    restore_after_merge(AgentState::Working).await;
}

#[tokio::test]
async fn a_related_merge_wakes_an_agent_stopped_between_turns_for_memory() {
    restore_after_merge(AgentState::Idle).await;
}

async fn restore_after_merge(state: AgentState) {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    let workspace = create(&manager, &repo, "waiting").await;
    let id = &workspace.id;
    let space = SpaceSelector::id(id);
    let (execution, _stop) = connected_agent(&manager, &workspace).await;
    let agents = &manager.agents;
    let report =
        |state| agents.set_agent_state(&*manager, &space, state, Some(execution.clone()), None);
    report(state).await.unwrap();
    let pr = item_url("pulls/1");
    relate_pr(&manager, id, &pr).await;
    let observe = |state| {
        poll_watched(
            &manager,
            id,
            &pr,
            Snapshot::default().with_state(Some(state)),
        )
    };
    observe(SnapshotState::Open).await;
    let updates = async || {
        manager
            .links
            .agent_updates(&*manager, &space)
            .await
            .unwrap()
            .updates
    };
    let pending = if state == AgentState::Working {
        observe(SnapshotState::Merged).await;
        Some(updates().await)
    } else {
        None
    };

    let pressure = Pressure::Memory(shoal_protocol::test_support::pressure::IN_USE);
    assert!(agents.stop_for_overload(&*manager, pressure).await);
    agents
        .queue_agent_restore(&*manager, &execution)
        .await
        .unwrap();
    let link = agents.agent_queue().link_restore(&execution);
    publish_recovery(&manager);
    if state == AgentState::Idle {
        let due = || agents.restore_due(&*manager, id, &execution);
        assert!(!due().await.unwrap());
        observe(SnapshotState::Merged).await;
        assert!(due().await.unwrap());
    }
    agents.dispatch_queue(&*manager).await.unwrap();
    let grant = guard(
        "the restore's admission",
        agents.await_restore_admission(&link),
    )
    .await
    .unwrap();
    if state == AgentState::Idle {
        assert_eq!(grant, Grant::Update);
    }
    drop(link);
    let protection = agents.agent_overload(&execution).await.unwrap();
    let admitted = crate::daemon::agents::AdmittedRestore { grant, protection };
    let resumed = agents.resume_agent_execution(&*manager, &execution, Some(admitted));
    assert!(resumed.await.unwrap());
    report(AgentState::Working).await.unwrap();

    let first = updates().await;
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0].kind, UpdateKind::Merged);
    assert_eq!(first[0].url, pr);
    if let Some(pending) = pending {
        assert_eq!(first, pending);
    }
    let delivery = vec![first[0].delivery.clone()];
    manager
        .links
        .acknowledge_pr_updates(&*manager, &space, delivery)
        .await
        .unwrap();
    observe(SnapshotState::Merged).await;
    assert_eq!(updates().await, []);
}
