use crate::hub_moves::held::remove_written_before;
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_ids::move_tickets::MoveTicket;
use std::time::{Duration, SystemTime};

use shoal_protocol::space_names::SpaceSelector;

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
    let reading = manager.spaces.held_package(&selector, false);
    tokio::pin!(reading);
    // The read waits for the claim rather than failing.
    tokio::select! {
        read = &mut reading => panic!("the read did not wait: {:?}", read.err()),
        () = refused => {}
    }
    packer.release().await.unwrap();

    reading.await.unwrap();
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
