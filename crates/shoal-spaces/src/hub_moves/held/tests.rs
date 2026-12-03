use crate::hub_moves::held::remove_written_before;
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_ids::move_tickets::MoveTicket;
use std::time::{Duration, SystemTime};

use shoal_protocol::{protocol::HeldPackageOf, space_names::SpaceSelector};

use crate::{removal::UnsavedWork, spaces::MovePacking, transfer::MoveDestination};

#[tokio::test]
async fn a_held_move_waits_for_its_reader_once_packed_until_its_time_is_up() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = (manager.register_repository(path.to_str().unwrap().into(), None, None))
        .await
        .unwrap();
    let work = (manager.create_workspace(&repo.id, "work".into(), None, None, None))
        .await
        .unwrap();
    let packing = MovePacking {
        unsaved: UnsavedWork::All,
        destination: MoveDestination::Held,
        carrying: Default::default(),
        again: false,
        ticket: MoveTicket::from("ticket".to_owned()),
    };
    let selector = SpaceSelector::id(&work.id);
    (manager
        .spaces
        .export_moving_space(&*manager, &selector, packing))
    .await
    .unwrap();
    let held = manager.spaces.held_for_reader().await.unwrap();
    assert!(held.contains(&work.id), "{held:?}");

    let expired = crate::time::UnixTime::from_seconds(0);
    let id = work.id.clone();
    (manager.store)
        .write(move |tx| crate::spaces::export::records::hold_until(tx, &id, expired))
        .await
        .unwrap();

    let held = manager.spaces.held_for_reader().await.unwrap();
    assert!(!held.contains(&work.id), "{held:?}");
}

#[tokio::test]
async fn a_read_of_a_held_package_waits_for_the_claim_its_packing_worker_holds() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = (manager.register_repository(path.to_str().unwrap().into(), None, None))
        .await
        .unwrap();
    let work = (manager.create_workspace(&repo.id, "work".into(), None, None, None))
        .await
        .unwrap();
    let packing = MovePacking {
        unsaved: UnsavedWork::All,
        destination: MoveDestination::Held,
        carrying: Default::default(),
        again: false,
        ticket: MoveTicket::from("ticket".to_owned()),
    };
    let selector = SpaceSelector::id(&work.id);
    (manager
        .spaces
        .export_moving_space(&*manager, &selector, packing))
    .await
    .unwrap();
    // As the worker that packed it holds its claim until it ends.
    let wanted = Wanted::exclusive(ClaimKind::OperationStep, [work.id.as_str()]);
    let packer = manager
        .spaces
        .claims
        .try_take(wanted)
        .await
        .unwrap()
        .unwrap();

    let refused = manager.spaces.claims.refused.notified();
    let of = HeldPackageOf::Move(MoveTicket::from("ticket".to_owned()));
    let reading = manager.spaces.held_package(&selector, &of);
    tokio::pin!(reading);
    // The read waits for the claim rather than failing.
    tokio::select! {
        read = &mut reading => panic!("the read did not wait: {:?}", read.err()),
        () = refused => {}
    }
    packer.release().await.unwrap();

    reading.await.unwrap();
}

#[tokio::test]
async fn a_read_or_release_of_a_held_package_never_takes_a_later_move_s() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = (manager.register_repository(path.to_str().unwrap().into(), None, None))
        .await
        .unwrap();
    let work = (manager.create_workspace(&repo.id, "work".into(), None, None, None))
        .await
        .unwrap();
    let selector = SpaceSelector::id(&work.id);
    let (earlier, later) = (MoveTicket::from("earlier"), MoveTicket::from("later"));
    let held = |ticket: &MoveTicket| MovePacking {
        unsaved: UnsavedWork::All,
        destination: MoveDestination::Held,
        carrying: Default::default(),
        again: false,
        ticket: ticket.clone(),
    };
    (manager.spaces)
        .export_moving_space(&*manager, &selector, held(&earlier))
        .await
        .unwrap();
    // As a finisher that holds the move's claim while the read waits.
    let wanted = Wanted::exclusive(ClaimKind::OperationStep, [work.id.as_str()]);
    let finisher = manager.spaces.claims.try_take(wanted).await.unwrap();
    let refused = manager.spaces.claims.refused.notified();
    let of = HeldPackageOf::Move(earlier.clone());
    let reading = manager.spaces.held_package(&selector, &of);
    tokio::pin!(reading);
    tokio::select! {
        read = &mut reading => panic!("the read did not wait: {:?}", read.err()),
        () = refused => {}
    }
    // The finisher gives the move up, and a later move takes its place.
    let (id, ticket) = (work.id.clone(), earlier.clone());
    (manager.store)
        .write(move |tx| crate::spaces::export::records::forget(tx, &id, &ticket))
        .await
        .unwrap();
    std::fs::remove_file(manager.spaces.staged_package(&work.id)).unwrap();
    (manager.spaces)
        .export_moving_space(&*manager, &selector, held(&later))
        .await
        .unwrap();
    finisher.unwrap().release().await.unwrap();

    assert!(reading.await.is_err());
    let released = manager.spaces.release_held_move(&selector, &earlier);
    assert!(released.await.is_err());
    let recorded = manager.spaces.move_record(&work.id).await.unwrap();
    assert_eq!(recorded.map(|record| record.ticket), Some(later.clone()));
    let of = HeldPackageOf::Move(later);
    assert!(manager.spaces.held_package(&selector, &of).await.is_ok());
}

#[tokio::test]
async fn a_held_move_given_back_goes_on_under_the_claim_its_release_took() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = (manager.register_repository(path.to_str().unwrap().into(), None, None))
        .await
        .unwrap();
    let work = (manager.create_workspace(&repo.id, "work".into(), None, None, None))
        .await
        .unwrap();
    let ticket = MoveTicket::from("ticket");
    let packing = MovePacking {
        unsaved: UnsavedWork::All,
        destination: MoveDestination::Held,
        carrying: Default::default(),
        again: false,
        ticket: ticket.clone(),
    };
    let selector = SpaceSelector::id(&work.id);
    (manager.spaces)
        .export_moving_space(&*manager, &selector, packing)
        .await
        .unwrap();

    (manager.spaces)
        .release_held_move(&selector, &ticket)
        .await
        .unwrap();

    // The finisher holds the claim the release took, which no other step
    // took meanwhile.
    let wanted = Wanted::exclusive(ClaimKind::OperationStep, [work.id.as_str()]);
    assert!(
        manager
            .spaces
            .claims
            .try_take(wanted)
            .await
            .unwrap()
            .is_none()
    );
    let record = manager.spaces.move_record(&work.id).await.unwrap().unwrap();
    assert_eq!(record.phase, crate::transfer::MovePhase::Packing);
}

#[test]
fn only_copies_written_before_their_reader_s_time_ran_out_go() {
    let directory = tempfile::tempdir().unwrap();
    let copy = directory.path().join("copy.shoal");
    std::fs::write(&copy, "package").unwrap();

    remove_written_before(directory.path(), SystemTime::UNIX_EPOCH).unwrap();
    assert!(copy.exists());

    let later = SystemTime::now() + Duration::from_secs(60);
    remove_written_before(directory.path(), later).unwrap();
    assert!(!copy.exists());
}

#[test]
fn no_copies_waiting_leave_nothing_to_remove() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("copies");

    remove_written_before(&missing, SystemTime::now()).unwrap();
}
