use super::*;
use crate::state::ExecutionState;
use shoal_core::execution::recovery::Stage;
use shoal_core::test_support::stalls::guard;
use shoal_daemon::test_daemon::overload::{blocked, executions, record, restart, store_reaches};
use shoal_protocol::space_names::SpaceSelector;

enum Interruption {
    Crash,
    Shutdown,
}

/// Protection stops the agent and the daemon goes away while its wrapper waits
/// for an automatic restore. The wrapper reattaches to the next daemon, which
/// continues the wait and restores the agent once load recovers.
async fn interrupt_while_protected(interruption: Interruption, stop: impl AsyncFnOnce(&Manager)) {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    stop(&manager).await;
    wait_paused(&manager, &workspace).await;
    let id = executions(&manager, &workspace).await[0].id.clone();
    if let Interruption::Shutdown = interruption {
        // A daemon stops accepting before it shuts down.
        fs::remove_file(&manager.paths.socket).unwrap();
        guard(
            "the stop for shutdown",
            manager.agents.stop_for_shutdown(&*manager),
        )
        .await;
    }
    serving.abort();
    let reopened = restart(&manager).await;
    // The waiting wrapper restores the agent, so only cleanup counts it as
    // stopped work.
    let saved = record(&reopened, &id).await.unwrap();
    assert_eq!(saved.stage, Some(Stage::Stopped));
    assert!(saved.waiting.is_some());
    assert!(reopened.agents.saved_pending(&workspace.id).await);
    assert!(
        !reopened
            .agents
            .saved(&workspace.id)
            .await
            .unwrap()
            .is_restorable()
    );
    let serving = serve_fixture(reopened.clone());
    // Reattachment restores the protection stop after recording the execution
    // as running.
    guard("the overload record", async {
        while !reopened.agents.agent_was_overloaded(&id).await {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert_eq!(
        executions(&reopened, &workspace).await[0].state,
        ExecutionState::Running
    );
    // The restore waits in the queue, which lets an update through here too.
    update_gets_through(&reopened).await;
    assert!(!launched.is_finished());
    assert!(!workspace.path.join("restored").exists());
    publish_recovery(&reopened);
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert_eq!(
        fs::read_to_string(workspace.path.join("restored")).unwrap(),
        "restored"
    );
    assert!(record(&reopened, &id).await.is_none());
    assert!(blocked(&reopened).await.is_empty());
    reopened.store.shutdown().await;
    serving.abort();
}

async fn stop_for_memory(manager: &Manager) {
    assert!(
        manager
            .agents
            .stop_for_overload(
                manager,
                shoal_daemon::test_daemon::Pressure::Memory(
                    shoal_protocol::test_support::pressure::IN_USE
                )
            )
            .await
    );
}

#[tokio::test]
async fn daemon_crash_under_memory_pressure_keeps_the_agent_waiting_for_its_restore() {
    interrupt_while_protected(Interruption::Crash, stop_for_memory).await;
}

#[tokio::test]
async fn daemon_crash_under_disk_pressure_keeps_the_agent_waiting_for_its_restore() {
    interrupt_while_protected(Interruption::Crash, async |manager| {
        let protection = shoal_protocol::model::Protection {
            cause: shoal_protocol::agent_ends::EndCause::DiskSpace {
                path: "/".into(),
                free_bytes: 0,
                stop_gib: 2,
                resume_gib: 5,
            },
            between_turns: false,
        };
        assert_eq!(
            manager
                .agents
                .stop_agents_for_disk_space(manager, &protection)
                .await
                .len(),
            1
        );
    })
    .await;
}

#[tokio::test]
async fn daemon_shutdown_hands_an_agent_waiting_for_its_restore_to_the_next_daemon() {
    interrupt_while_protected(Interruption::Shutdown, stop_for_memory).await;
}

/// Protection saved its stop, then an update restarted the daemon before the
/// stop reached the wrapper, which detached with its agent still running.
#[tokio::test]
async fn update_restart_discards_a_stop_that_never_reached_the_agent() {
    let (_root, manager, workspace, serving) = fixture().await;
    let launched = launch(&manager, &workspace);
    wait_started(&manager, &workspace).await;
    let id = executions(&manager, &workspace).await[0].id.clone();
    {
        use shoal_core::execution::recovery::{Record, RecordExt as _};
        let agent = shoal_protocol::executions::TrackedAgent::named("fixture");
        let cause = shoal_protocol::agent_ends::EndCause::Pressure {
            load: shoal_protocol::agent_ends::Load::Memory,
            reading: None,
        };
        let record = Record::new(&agent, Some(&cause), Stage::Stopping, None);
        (manager
            .agents
            .seed_saved_record(&*manager, &workspace.id, &id, record, None))
        .await
        .unwrap();
    }
    // A daemon stops accepting before it shuts down; the next one serves the
    // reattachment.
    fs::remove_file(&manager.paths.socket).unwrap();
    guard(
        "the stop for shutdown",
        manager.agents.stop_for_shutdown(&*manager),
    )
    .await;
    serving.abort();
    let reopened = restart(&manager).await;
    // The live wrapper may still reattach, so nothing is decided yet.
    assert_eq!(
        reopened
            .agents
            .reconcile_interrupted_agents(&*reopened,)
            .await
            .unwrap()
            .waiting
            .len(),
        1
    );
    assert_eq!(
        record(&reopened, &id).await.unwrap().stage,
        Some(Stage::Stopping)
    );
    let serving = serve_fixture(reopened.clone());
    // Reattachment commits `Running`, then discards the stop before it
    // releases the connection lock.
    store_reaches(&reopened, async || {
        executions(&reopened, &workspace).await[0].state == ExecutionState::Running
    })
    .await;
    drop(reopened.agents.executions().connections().await);
    assert!(record(&reopened, &id).await.is_none());
    assert!(blocked(&reopened).await.is_empty());
    // A stop the agent receives saves the wrapper's record as usual.
    guard(
        "the space's stop",
        reopened.agents.stop_space(
            &*reopened,
            &SpaceSelector::id(&workspace.id),
            StopRequest::manual(),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        guard("the launched agent's exit", launched)
            .await
            .unwrap()
            .unwrap(),
        0
    );
    assert_eq!(
        record(&reopened, &id).await.unwrap().stage,
        Some(Stage::Stopped)
    );
    reopened.store.shutdown().await;
    serving.abort();
}
