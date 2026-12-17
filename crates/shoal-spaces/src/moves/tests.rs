use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_daemon_base::operations::fake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use super::{Sightings, moves_here};
use crate::refusal::Reason;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::transfer::{MachineDestination, MoveDestination, MoveOrder, SshDestination};

#[tokio::test]
async fn a_move_packs_only_for_a_worker_this_daemon_run_started_under_its_claim() {
    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);
    let started = manager
        .spaces
        .spawn_claiming(held_move(&chat.id), None, Caller::root())
        .await;
    let worker = started.unwrap().unwrap();

    let step = manager.spaces.packing_step(&selector, &worker).await;
    assert!(step.is_ok());
    // As a worker of an earlier daemon run, which this one did not start,
    // while the claim of this one's worker holds the space.
    let refused = manager
        .spaces
        .packing_step(&selector, "earlier-worker")
        .await
        .err()
        .unwrap();
    assert_eq!(Reason::of(&refused), Some(Reason::MoveInProgress));
    let wanted = Wanted::exclusive(ClaimKind::OperationStep, [chat.id.as_str()]);
    assert!(
        manager
            .spaces
            .claims
            .try_take(wanted)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_step_without_a_worker_waits_for_the_step_that_holds_the_move() {
    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);

    let first = manager.spaces.claim_step(&selector, None).await.unwrap();
    let mut second = Box::pin(manager.spaces.claim_step(&selector, None));
    assert!(futures_util::poll!(second.as_mut()).is_pending());
    drop(first);
    assert!(second.await.is_ok());
    // A worker of an earlier daemon run carries no step of it.
    let earlier = (manager.spaces)
        .claim_step(&selector, Some("earlier-worker"))
        .await
        .err()
        .unwrap();
    assert_eq!(Reason::of(&earlier), Some(Reason::MoveInProgress));
}

#[tokio::test]
async fn a_worker_s_claim_stays_held_until_its_steps_end() {
    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let selector = SpaceSelector::id(&chat.id);
    let started = manager
        .spaces
        .spawn_claiming(held_move(&chat.id), None, Caller::root())
        .await;
    let worker = started.unwrap().unwrap();
    let step = manager.spaces.packing_step(&selector, &worker).await;
    let step = step.unwrap();

    fake::take(&worker).exit(1);
    manager.spaces.operations.ended(&worker).await;
    let wanted = || Wanted::exclusive(ClaimKind::OperationStep, [chat.id.as_str()]);
    let claims = &manager.spaces.claims;
    // The step the worker asked for still runs.
    assert!(claims.try_take(wanted()).await.unwrap().is_none());
    drop(step);
    assert!(claims.take(wanted()).await.is_ok());
    let late = manager.spaces.worker_step(&worker).await.err().unwrap();
    assert_eq!(Reason::of(&late), Some(Reason::MoveInProgress));
}

fn held_move(space: &SpaceId) -> MoveOrder {
    MoveOrder {
        spaces: vec![space.clone()],
        destination: MoveDestination::Held,
        recursive: false,
        keep: false,
        checkpoint: None,
        consent: None,
        check_only: false,
    }
}

#[tokio::test]
async fn a_failed_carrier_record_starts_no_worker() {
    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let space = chat.id.clone();
    manager
        .store
        .write(move |tx| crate::spaces::export::records::tests::moving(tx, &space))
        .await
        .unwrap();
    manager
        .store
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER reject_worker BEFORE INSERT ON log WHEN NEW.kind='space_operations'
             BEGIN SELECT RAISE(ABORT, 'worker record failed'); END;",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let error = manager
        .spaces
        .spawn_claiming(held_move(&chat.id), None, Caller::root())
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("worker record failed"),
        "{error:#}"
    );
    assert!(!manager.spaces.operations.runs_in(&chat.id));
}

#[tokio::test]
async fn another_spaces_claim_cannot_start_a_move() {
    let manager = Fixture::new().await;
    let space = SpaceId::generate();
    let claim = manager
        .spaces
        .claim_move(&[SpaceId::generate()])
        .await
        .unwrap()
        .unwrap();
    let work = shoal_daemon_base::operations::MoveWorker::Start(held_move(&space));
    let result = manager
        .spaces
        .operations
        .record_move(work, claim, Caller::root())
        .await;
    let error = result.err().unwrap();
    assert!(error.to_string().contains("claim"), "{error}");
    assert!(!manager.spaces.operations.runs_in(&space));
}

#[tokio::test]
async fn a_finisher_refuses_a_record_for_an_earlier_move() {
    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let space = chat.id.clone();
    manager
        .store
        .write(move |tx| crate::spaces::export::records::tests::moving(tx, &space))
        .await
        .unwrap();
    let mut record = manager.spaces.move_record(&chat.id).await.unwrap().unwrap();
    record.ticket = shoal_ids::move_tickets::MoveTicket::generate();
    let claim = manager
        .spaces
        .claim_move(std::slice::from_ref(&chat.id))
        .await
        .unwrap()
        .unwrap();
    let error = manager
        .spaces
        .start_finisher(claim, record)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("changed"), "{error}");
    assert!(!manager.spaces.operations.runs_in(&chat.id));
}

#[tokio::test]
async fn a_move_after_a_turn_starts_with_the_id_on_the_waiting_move() {
    use crate::spaces::export::records;
    use shoal_daemon_base::operations::MoveWorker;

    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let caller = Caller::of_space(chat.id.clone());
    let order = held_move(&chat.id);
    manager
        .spaces
        .move_after_turn(&caller, order.clone())
        .await
        .unwrap();
    let claim = manager
        .spaces
        .claim_move(&order.spaces)
        .await
        .unwrap()
        .unwrap();
    let recorded = manager
        .spaces
        .operations
        .record_move(MoveWorker::AfterTurn(order), claim, &caller)
        .await
        .unwrap();
    let waiting = records::all_waiting(&manager.store.state());
    assert_eq!(waiting[0].1.worker.as_deref(), Some(recorded.id()));

    let id = manager
        .spaces
        .start_move_worker(recorded, None)
        .await
        .unwrap();
    assert_eq!(waiting[0].1.worker, Some(fake::take(&id).order.id));
}

#[tokio::test]
async fn a_replaced_move_cannot_assign_a_worker_or_forget_the_new_order() {
    use crate::spaces::export::records;
    use shoal_daemon_base::operations::MoveWorker;

    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    let caller = Caller::of_space(chat.id.clone());
    let old = held_move(&chat.id);
    let new = MoveOrder {
        keep: true,
        ..old.clone()
    };
    manager
        .spaces
        .move_after_turn(&caller, new.clone())
        .await
        .unwrap();
    let claim = manager
        .spaces
        .claim_move(&old.spaces)
        .await
        .unwrap()
        .unwrap();
    let result = manager
        .spaces
        .operations
        .record_move(MoveWorker::AfterTurn(old.clone()), claim, &caller)
        .await;
    let error = result.err().unwrap();
    assert!(error.to_string().contains("changed"), "{error}");
    let expected = records::WaitingMove {
        order: old,
        worker: None,
    };
    let mover = chat.id.clone();
    let forgotten = manager
        .store
        .write(move |tx| records::forget_untaken(tx, &mover, &expected))
        .await
        .unwrap();
    assert!(!forgotten);
    let waiting = records::all_waiting(&manager.store.state());
    assert_eq!(
        waiting[0].1,
        records::WaitingMove {
            order: new,
            worker: None
        }
    );
    assert!(!manager.spaces.operations.runs_in(&chat.id));
}

fn sightings(running_elsewhere: bool, removed_here: bool, kept_elsewhere: bool) -> Sightings {
    Sightings {
        running_elsewhere,
        removed_here,
        kept_elsewhere,
    }
}

fn destinations_moved_from_the_space_s_machine() -> [MoveDestination; 3] {
    let machine = MoveDestination::Machine(MachineDestination {
        machine: "laptop".into(),
        member: None,
        resume: true,
    });
    let ssh = MoveDestination::Ssh(SshDestination {
        host: "server".into(),
        shoal: None,
        resume: true,
    });
    [machine, ssh, MoveDestination::Held]
}

fn file() -> MoveDestination {
    MoveDestination::File {
        path: "/work/moved".into(),
    }
}

#[test]
fn a_move_of_a_space_another_machine_runs_goes_there_past_a_record_here() {
    let taken_over = sightings(true, true, false);
    for destination in destinations_moved_from_the_space_s_machine() {
        assert!(!moves_here(&taken_over, &destination), "{destination:?}");
    }
}

#[test]
fn a_record_here_moves_from_here_before_a_record_elsewhere() {
    for kept_elsewhere in [false, true] {
        let removed = sightings(false, true, kept_elsewhere);
        for destination in destinations_moved_from_the_space_s_machine()
            .into_iter()
            .chain([file()])
        {
            assert!(moves_here(&removed, &destination), "{destination:?}");
        }
    }
}

#[test]
fn a_move_to_a_file_reads_a_space_another_machine_runs_or_keeps() {
    for elsewhere in [sightings(true, false, false), sightings(false, false, true)] {
        assert!(moves_here(&elsewhere, &file()));
        for destination in destinations_moved_from_the_space_s_machine() {
            assert!(!moves_here(&elsewhere, &destination), "{destination:?}");
        }
    }
    assert!(!moves_here(&sightings(false, false, false), &file()));
}
