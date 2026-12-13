use crate::daemon::scope::Caller;
use crate::daemon::spaces::export::records;
use crate::protocol::operations::Ended;
use crate::protocol::operations::Failure;
use crate::transfer::MoveOrder;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    daemon::test_support::{self, manager, repository},
    transfer::{MachineDestination, MoveDestination},
};

/// A move of `spaces` to the joined machine desk.
fn order(spaces: &[&SpaceId], keep: bool) -> MoveOrder {
    MoveOrder {
        spaces: spaces.iter().map(|&id| id.clone()).collect(),
        destination: MoveDestination::Machine(MachineDestination {
            machine: "desk".into(),
            member: None,
            resume: true,
        }),
        recursive: false,
        keep,
        checkpoint: None,
        consent: None,
        check_only: false,
    }
}

#[tokio::test]
async fn a_move_waits_for_the_turn_of_the_agent_it_would_stop() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = (manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let worker = (manager.create_workspace(&repo.id, "worker".into(), None, None, None))
        .await
        .unwrap();
    let below = SpaceSelector::id(&worker.id);
    let child =
        (manager
            .spaces
            .create_child(&*manager, &below, "child".into(), None, Default::default()))
        .await
        .unwrap();
    let stops = async |caller: &SpaceId, order: &MoveOrder| {
        let caller = Caller::of_space(caller.clone());
        manager
            .spaces
            .move_stops_caller(&*manager, &caller, order)
            .await
            .unwrap()
    };

    assert!(stops(&worker.id, &order(&[&worker.id], false)).await);
    assert!(!stops(&worker.id, &order(&[&child.id], false)).await);
    assert!(!stops(&worker.id, &order(&[&worker.id], true)).await);
}

#[tokio::test]
async fn a_move_that_left_its_space_here_tells_its_agent_once_it_ended() {
    let (_root, manager) = manager().await;
    let chat = test_support::chat(&manager, "planner", "chat", None, None).await;
    let caller = Caller::of_space(chat.id.clone());
    manager
        .spaces
        .move_after_turn(&caller, order(&[&chat.id], false))
        .await
        .unwrap();
    let space = chat.id.clone();
    (manager.store)
        .write(move |tx| records::started(tx, &space, Some((&order(&[&space], false), "op"))))
        .await
        .unwrap();
    let question = "Move chat planner to machine desk".to_owned();
    let ended = Ended::Failed(Failure::Unconfirmed { question });

    manager
        .spaces
        .tell_move_after_turn(&*manager, "op", &ended)
        .await;

    let told = (manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&chat.id)))
    .await
    .unwrap();
    assert!(told[0].message.contains("--yes"), "{}", told[0].message);
    let waiting = records::all_waiting(&manager.store.state());
    assert!(waiting.is_empty());
    // A move that ran no recorded move tells no one.
    manager
        .spaces
        .tell_move_after_turn(&*manager, "other", &ended)
        .await;
    let told = (manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&chat.id)))
    .await
    .unwrap();
    assert_eq!(told.len(), 1);
}

#[tokio::test]
async fn a_move_whose_worker_a_restart_cut_off_before_it_took_the_space_starts_again() {
    let (_root, manager) = manager().await;
    let chat = test_support::chat(&manager, "planner", "chat", None, None).await;
    let caller = Caller::of_space(chat.id.clone());
    manager
        .spaces
        .move_after_turn(&caller, order(&[&chat.id], false))
        .await
        .unwrap();
    let space = chat.id.clone();
    // As an operation of the daemon before a restart.
    (manager.store)
        .write(move |tx| {
            records::started(
                tx,
                &space,
                Some((&order(&[&space], false), "before-restart")),
            )
        })
        .await
        .unwrap();

    manager
        .spaces
        .finish_interrupted_moves(&*manager)
        .await
        .unwrap();

    let waiting = records::all_waiting(&manager.store.state());
    let [(mover, waiting)] = waiting.as_slice() else {
        panic!("{waiting:?}");
    };
    assert_eq!((mover, waiting.worker.as_deref()), (&chat.id, None));
}

/// An agent queued while a move waits for a turn's end may wait for the
/// moving space, so the move checks the queue's waits again before it
/// starts, and its agent hears why it did not.
#[tokio::test]
async fn a_move_after_a_turn_refuses_to_part_a_wait_queued_meanwhile() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = (manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let mut created = Vec::new();
    for name in ["moving", "waiting"] {
        let creating = manager.create_workspace(&repo.id, name.into(), None, None, None);
        created.push(creating.await.unwrap());
    }
    let [moving, waiting] = <[crate::model::Workspace; 2]>::try_from(created).unwrap();
    let caller = Caller::of_space(moving.id.clone());
    manager
        .spaces
        .move_after_turn(&caller, order(&[&moving.id], false))
        .await
        .unwrap();
    let request = crate::model::QueueRequest {
        blockers: vec![shoal_protocol::progress::Blocker::Space(
            moving.id.to_string(),
        )],
        ..crate::daemon::agent_service::tests::queue::launch_in(&waiting, false)
    };
    manager.agents.queue_add(&*manager, request).await.unwrap();

    manager
        .spaces
        .start_moves_after_turns(&*manager)
        .await
        .unwrap();

    assert!(records::all_waiting(&manager.store.state()).is_empty());
    let told = (manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&moving.id)))
    .await
    .unwrap();
    let message = &told[0].message;
    assert!(
        message.contains("the agent queued in waiting waits for moving"),
        "{message}"
    );
}

#[tokio::test]
async fn a_failed_record_after_a_turn_starts_no_worker_and_tells_the_mover() {
    let (_root, manager) = manager().await;
    let chat = test_support::chat(&manager, "planner", "chat", None, None).await;
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&chat.id),
            crate::state::AgentState::Idle,
            None,
            None,
        )
        .await
        .unwrap();
    let caller = Caller::of_space(chat.id.clone());
    manager
        .spaces
        .move_after_turn(&caller, order(&[&chat.id], false))
        .await
        .unwrap();
    manager.store.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER reject_worker BEFORE INSERT ON log WHEN NEW.kind='space_operations' AND NEW.body IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 'worker record failed'); END;",
        )?;
        Ok(())
    }).await.unwrap();
    manager
        .spaces
        .start_moves_after_turns(&*manager)
        .await
        .unwrap();
    assert!(!manager.operations.runs_in(&chat.id));
    assert!(records::all_waiting(&manager.store.state()).is_empty());
    let told = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    let message = &told[0].message;
    assert!(message.contains("worker record failed"), "{message}");
}
