use std::path::Path;

use shoal_daemon_base::Absent;
use shoal_protocol::links::approved_push::ApprovedPushEvent;
use shoal_protocol::test_support;
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::approved_push::tests::approved;

fn repository(tx: &Write<'_>) -> RepositoryId {
    let repository = test_support::repository("repo", Path::new("/repo"));
    seeds::repository(tx, &repository).unwrap();
    repository.id
}

fn begun(tx: &Write<'_>) -> OperationId {
    let id = begin_claimed(tx, &repository(tx), approved(), 1).unwrap();
    let approval = assign(tx, id, ClaimId::for_test(1), "push-1").unwrap();
    assert_eq!(approval, approved().approval);
    id
}

/// A report whose step ends nothing, so it reads no approval request.
fn report(
    tx: &Write<'_>,
    id: OperationId,
    worker: &str,
    event: ApprovedPushEvent,
) -> Result<Stepped> {
    let binding = Binding {
        claim: ClaimId::for_test(1),
        worker: worker.into(),
    };
    step(tx, &Absent, id, &binding, &Event::Worker(&event)).map(|(_, stepped)| stepped)
}

#[test]
fn an_approved_push_records_its_worker_and_hears_from_it_alone() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let found = of_operation(&tx.state(), "push-1").unwrap().unwrap();
    assert_eq!((found.id, found.state), (id, ApprovedPushState::Pushing));
    assert!(found.claimed);
    let begun = report(&tx, id, "push-1", ApprovedPushEvent::Begun).unwrap();
    assert!(
        matches!(&begun, Stepped::Worker(ApprovedPushAction::Push { push, .. }) if *push == approved().push),
        "{begun:?}"
    );
    let error = report(&tx, id, "push-0", ApprovedPushEvent::Begun).unwrap_err();
    assert!(error.to_string().contains("push-0"), "{error}");
}

#[test]
fn an_approval_carries_out_one_push_at_a_time() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let repository = repository(&tx);
    let id = begin_claimed(&tx, &repository, approved(), 1).unwrap();
    assert_eq!(
        of_approval(&tx.state(), &approved().approval).unwrap(),
        Some(id)
    );
    let again = begin_claimed(&tx, &repository, approved(), 2);
    assert!(again.is_err(), "{again:?}");
}

#[test]
fn deciding_is_recorded_before_the_daemon_decides_the_request() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let stepped = report(&tx, id, "push-1", ApprovedPushEvent::Pushed).unwrap();
    assert!(matches!(stepped, Stepped::Decide(_)), "{stepped:?}");
    let push = recorded(&tx.state(), id).unwrap().unwrap();
    assert_eq!(push.state, ApprovedPushState::Deciding);
}
