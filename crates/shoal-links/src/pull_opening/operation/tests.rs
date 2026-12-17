use std::path::Path;

use shoal_protocol::links::pull_opening::{PullOpeningEvent, PullOpeningStep};
use shoal_protocol::protocol::operations::Failure;
use shoal_protocol::test_support;
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::pull_opening::tests::{opened, opening};

/// Record a PR opening in a repository `repo`, carried out by the worker
/// `worker-1`.
fn begun(tx: &Write<'_>) -> OperationId {
    let repository = test_support::repository("repo", Path::new("/repo"));
    seeds::repository(tx, &repository).unwrap();
    let id = begin_claimed(tx, &repository.id, opening(), 1).unwrap();
    assign(tx, id, ClaimId::for_test(1), "worker-1").unwrap();
    id
}

fn report(
    tx: &Write<'_>,
    id: OperationId,
    worker: &str,
    event: PullOpeningEvent,
) -> Result<Stepped> {
    let binding = Binding {
        claim: ClaimId::for_test(1),
        worker: worker.into(),
    };
    step(tx, id, &binding, &Event::Worker(&event)).map(|(_, stepped)| stepped)
}

#[test]
fn a_pr_opening_records_its_worker_and_hears_from_it_alone() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let found = of_operation(&tx.state(), "worker-1").unwrap().unwrap();
    assert_eq!((found.id, found.state), (id, PullOpeningState::Pushing));
    assert!(found.claimed);
    let begun = report(&tx, id, "worker-1", PullOpeningEvent::Begun).unwrap();
    assert!(
        matches!(begun, Stepped::Next(PullOpeningAction::Push { .. })),
        "{begun:?}"
    );
    let error = report(&tx, id, "worker-0", PullOpeningEvent::Begun).unwrap_err();
    assert!(error.to_string().contains("worker-0"), "{error}");
}

#[test]
fn the_opening_is_recorded_before_its_worker_opens_the_pr() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let pushed = PullOpeningEvent::Pushed { held: true };
    let Stepped::Next(PullOpeningAction::Open { held, .. }) =
        report(&tx, id, "worker-1", pushed).unwrap()
    else {
        panic!("a pushed branch's PR opens");
    };
    assert!(held);
    let opening = recorded(&tx.state(), id).unwrap().unwrap();
    assert_eq!(opening.state, PullOpeningState::Opening);
    assert!(opening.record.push_held);
}

#[test]
fn a_pr_opening_that_ends_is_forgotten() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let pushed = PullOpeningEvent::Pushed { held: false };
    report(&tx, id, "worker-1", pushed).unwrap();
    let ended = report(
        &tx,
        id,
        "worker-1",
        PullOpeningEvent::Opened { outcome: opened() },
    );
    assert!(
        matches!(
            ended,
            Ok(Stepped::Ended {
                ending: Ending::Opened(_),
                ..
            })
        ),
        "{ended:?}"
    );
    assert!(recorded(&tx.state(), id).unwrap().is_none());
    assert!(all(&tx.state()).unwrap().is_empty());
}

#[test]
fn a_cancel_is_recorded_until_the_worker_s_next_report_ends_the_opening() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let opening = recorded(&tx.state(), id).unwrap().unwrap();
    let (decision, stepped) = change(&tx, &opening, &Event::Cancel).unwrap();
    assert!(decision.interrupt);
    assert!(matches!(stepped, Stepped::Next(_)), "{stepped:?}");
    assert!(recorded(&tx.state(), id).unwrap().unwrap().record.cancelled);
    let failed = PullOpeningEvent::Failed {
        step: PullOpeningStep::Push,
        failure: Failure::PushFailed {
            message: "interrupted".to_owned(),
        },
    };
    let ended = report(&tx, id, "worker-1", failed);
    assert!(
        matches!(
            ended,
            Ok(Stepped::Ended {
                ending: Ending::Cancelled,
                ..
            })
        ),
        "{ended:?}"
    );
    assert!(recorded(&tx.state(), id).unwrap().is_none());
}

#[test]
fn a_restart_clears_the_worker_until_assignment() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let opening = recorded(&tx.state(), id).unwrap().unwrap();
    change(&tx, &opening, &Event::Restarted).unwrap();
    let opening = recorded(&tx.state(), id).unwrap().unwrap();
    assert!(opening.record.resumed && opening.record.worker.is_none());
    assert!(report(&tx, id, "worker-2", PullOpeningEvent::Begun).is_err());
}

#[test]
fn only_a_claimed_pr_opening_accepts_a_worker_assignment() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let repository = test_support::repository("repo", Path::new("/repo"));
    seeds::repository(&tx, &repository).unwrap();
    let kind = LinkOperationKind::PullOpening;
    let record = LinkOperation::PullOpening(opening());
    let id = LinkOperations::start(&tx, &repository.id, kind, decide::FIRST, record);
    let error = assign(&tx, id, ClaimId::for_test(1), "worker-1").unwrap_err();
    assert!(error.to_string().contains("claim"), "{error}");
    let restarted = restart(&tx, id, 1).unwrap();
    assert!(matches!(restarted, Some((_, Stepped::Next(_)))));
    assert!(assign(&tx, id, ClaimId::for_test(2), "other").is_err());
    assign(&tx, id, ClaimId::for_test(1), "worker-1").unwrap();
    assert!(assign(&tx, id, ClaimId::for_test(1), "worker-2").is_err());
}

#[test]
fn restart_recovery_leaves_a_pr_opening_this_run_claimed() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    assert!(restart(&tx, id, 2).unwrap().is_none());
    let opening = recorded(&tx.state(), id).unwrap().unwrap();
    assert!(!opening.record.resumed);
    assert_eq!(opening.record.worker.as_deref(), Some("worker-1"));
}

#[test]
fn a_replacement_takes_the_opening_over_from_the_worker_it_records() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let binding = |worker: &str| Binding {
        claim: ClaimId::for_test(1),
        worker: worker.into(),
    };
    assert!(replace(&tx, id, &binding("worker-0"), "worker-1/2").is_err());
    replace(&tx, id, &binding("worker-1"), "worker-1/2").unwrap();
    let found = of_operation(&tx.state(), "worker-1").unwrap().unwrap();
    assert_eq!(found.record.worker.as_deref(), Some("worker-1/2"));
    assert!(report(&tx, id, "worker-1", PullOpeningEvent::Begun).is_err());
    report(&tx, id, "worker-1/2", PullOpeningEvent::Begun).unwrap();
}

#[test]
fn a_revert_s_worker_assignment_refuses_a_pr_opening() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let error = crate::operations::assign_revert(&tx, id, ClaimId::for_test(1), "w").unwrap_err();
    assert!(error.to_string().contains("is no revert"), "{error}");
}

#[test]
fn a_posted_pr_stays_with_the_opening_of_its_workspace_until_the_opening_ends() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let id = begun(&tx);
    let pull = PostedPull {
        number: 9,
        body: "Body".into(),
        unfinished: None,
    };
    keep_posted(&tx, id, pull.clone()).unwrap();
    let workspace = opening().workspace;
    let posted = |workspace: &SpaceId| {
        let record = of_workspace(&tx.state(), id, workspace).unwrap();
        record.map(|record| record.posted)
    };
    assert_eq!(posted(&workspace), Some(Some(pull.clone())));
    assert_eq!(posted(&SpaceId::generate()), None);

    let failure = Failure::PushFailed {
        message: "refused".into(),
    };
    let step = PullOpeningStep::Push;
    report(
        &tx,
        id,
        "worker-1",
        PullOpeningEvent::Failed { step, failure },
    )
    .unwrap();
    keep_posted(&tx, id, pull).unwrap();
    assert_eq!(posted(&workspace), None);
}
