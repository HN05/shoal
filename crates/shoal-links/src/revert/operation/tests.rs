use std::path::Path;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::revert::RevertEvent;
use shoal_protocol::test_support;
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::revert::tests::git_revert;

/// Record a revert with Git of a repository `repo`, carried out by the
/// worker `worker-1`.
fn begun(tx: &Write<'_>) -> OperationId {
    let repository = test_support::repository("repo", Path::new("/repo"));
    seeds::repository(tx, &repository).unwrap();
    let id = begin_claimed(tx, &repository.id, git_revert(), 1).unwrap();
    assign(tx, id, ClaimId::for_test(1), "worker-1").unwrap();
    id
}

fn report(tx: &Write<'_>, id: OperationId, worker: &str, event: RevertEvent) -> Result<Stepped> {
    let binding = Binding {
        claim: ClaimId::for_test(1),
        worker: worker.into(),
    };
    step(tx, id, &binding, &Event::Worker(&event)).map(|(_, stepped)| stepped)
}

#[test]
fn a_revert_records_its_worker_and_hears_from_it_alone() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let found = of_operation(&tx.state(), "worker-1").unwrap().unwrap();
    assert_eq!((found.id, found.state), (id, RevertState::Creating));
    assert!(found.claimed);
    let Stepped::Next(RevertAction::Create { name, .. }) =
        report(&tx, id, "worker-1", RevertEvent::Begun).unwrap()
    else {
        panic!("a new revert creates its workspace");
    };
    assert_eq!(name, "revert-4");
    let error = report(&tx, id, "worker-0", RevertEvent::Begun).unwrap_err();
    assert!(error.to_string().contains("worker-0"), "{error}");
}

#[test]
fn each_step_records_its_state_before_its_worker_takes_it() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let created = RevertEvent::Created {
        workspace: "revert-4".into(),
    };
    let Stepped::Next(RevertAction::Prepare { workspace, .. }) =
        report(&tx, id, "worker-1", created).unwrap()
    else {
        panic!("a created workspace is prepared");
    };
    assert_eq!(workspace, SpaceId::from("revert-4"));
    let revert = recorded(&tx.state(), id).unwrap().unwrap();
    assert_eq!(revert.state, RevertState::Preparing);
    assert_eq!(revert.record.workspace, Some(SpaceId::from("revert-4")));
}

#[test]
fn a_revert_that_ends_is_forgotten() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let failed = RevertEvent::Failed {
        step: shoal_protocol::links::revert::RevertStep::Create,
        message: "no room".to_owned(),
    };
    let Stepped::Next(RevertAction::Remove { .. }) = report(&tx, id, "worker-1", failed).unwrap()
    else {
        panic!("a failed creation removes any workspace it made");
    };
    let removed = report(&tx, id, "worker-1", RevertEvent::Removed).unwrap();
    let Stepped::Ended { ending, .. } = removed else {
        panic!("a revert whose workspace is gone ends");
    };
    assert_eq!(
        ending,
        Ending::Failed {
            message: "no room".to_owned()
        }
    );
    assert!(recorded(&tx.state(), id).unwrap().is_none());
    assert!(all(&tx.state()).unwrap().is_empty());
}

#[test]
fn a_restart_clears_the_worker_until_assignment() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let revert = recorded(&tx.state(), id).unwrap().unwrap();
    let (decision, _) = change(&tx, &revert, &Event::Restarted { created: None }).unwrap();
    assert_eq!(decision.next, Next::Stay);
    let revert = recorded(&tx.state(), id).unwrap().unwrap();
    assert!(revert.record.resumed && revert.record.worker.is_none());
    assert!(report(&tx, id, "worker-2", RevertEvent::Begun).is_err());
}

#[test]
fn a_revert_never_takes_a_branch_another_revert_holds() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let repository = recorded(&tx.state(), id).unwrap().unwrap().repository;
    let reserved = reserved_branches(&tx.state(), &repository).unwrap();
    assert_eq!(reserved, [BranchName::from("revert-4")]);
    let error = begin(&tx, &repository, git_revert()).unwrap_err();
    assert!(error.to_string().contains("revert-4"), "{error}");
    assert!(begin(&tx, &repository, crate::revert::tests::forge_revert()).is_ok());
}

#[test]
fn only_a_claimed_revert_accepts_a_worker_assignment() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let repository = test_support::repository("repo", Path::new("/repo"));
    seeds::repository(&tx, &repository).unwrap();
    let id = begin(&tx, &repository.id, git_revert()).unwrap();
    let error = assign(&tx, id, ClaimId::for_test(1), "worker-1").unwrap_err();
    assert!(error.to_string().contains("claim"), "{error}");
    let restarted = restart(&tx, id, None, 1).unwrap();
    assert!(matches!(restarted, Some((_, Stepped::Next(_)))));
    assert!(assign(&tx, id, ClaimId::for_test(2), "other").is_err());
    assign(&tx, id, ClaimId::for_test(1), "worker-1").unwrap();
    assert!(assign(&tx, id, ClaimId::for_test(1), "worker-2").is_err());
}

#[test]
fn restart_recovery_leaves_a_revert_this_run_claimed() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    assert!(restart(&tx, id, None, 2).unwrap().is_none());
    let revert = recorded(&tx.state(), id).unwrap().unwrap();
    assert!(!revert.record.resumed);
    assert_eq!(revert.record.worker.as_deref(), Some("worker-1"));
}

#[test]
fn only_the_current_claim_and_attempt_can_replace_or_advance_a_worker() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let first = Binding {
        claim: ClaimId::for_test(1),
        worker: "worker-1".into(),
    };
    let wrong = Binding {
        claim: ClaimId::for_test(2),
        ..first.clone()
    };
    assert!(replace(&tx, id, &wrong, "worker-1/1").is_err());
    assert!(step(&tx, id, &wrong, &Event::Cancel).is_err());
    replace(&tx, id, &first, "worker-1/1").unwrap();
    assert!(replace(&tx, id, &first, "worker-1/2").is_err());
    assert!(step(&tx, id, &first, &Event::Cancel).is_err());
    let current = of_operation(&tx.state(), "worker-1").unwrap().unwrap();
    assert_eq!(current.record.worker.as_deref(), Some("worker-1/1"));
    assert!(!current.record.cancelled);
}
