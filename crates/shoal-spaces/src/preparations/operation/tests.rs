use shoal_protocol::protocol::operations::preparation::PreparationStep;
use shoal_protocol::protocol::operations::{Failure, Preparation};
use shoal_store::claims::{ClaimKind, ClaimMode, StoredClaim};
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::preparations::tests::{every_step, nothing, record};

const CLAIM: ClaimId = ClaimId::new(1);
const FIRST: &str = "operation/1";
const SECOND: &str = "operation/2";

fn unassigned() -> PreparationRecord {
    PreparationRecord {
        worker: None,
        ..record(every_step())
    }
}

fn binding(worker: &str) -> Binding {
    Binding {
        claim: CLAIM,
        worker: worker.to_owned(),
    }
}

fn begun(tx: &Write<'_>) -> Preparing {
    let workspace = seeds::ready_workspace(tx, "repo", "w", "fix").unwrap();
    seeds::claim(tx, step_claim(CLAIM));
    let begun = begin(tx, &workspace.id, unassigned(), (None, false), CLAIM).unwrap();
    assign(tx, begun.id, CLAIM, "operation").unwrap();
    replace(tx, begun.id, &binding("operation"), FIRST).unwrap();
    begun
}

fn step_claim(id: ClaimId) -> StoredClaim {
    StoredClaim {
        id,
        kind: ClaimKind::OperationStep,
        mode: ClaimMode::Exclusive,
        subjects: vec![format!("preparation:{}", i64::from(id))],
        daemon_run: "run".to_owned(),
    }
}

fn reply(tx: &Write<'_>, event: &PreparationEvent) -> Reply {
    report(tx, FIRST, event).unwrap().reply
}

fn done(tx: &Write<'_>, step: PreparationStep) -> Reply {
    reply(tx, &PreparationEvent::Done { step, agent: None })
}

fn advance(tx: &Write<'_>, until: PreparationStep) {
    reply(tx, &PreparationEvent::Begun);
    let steps = [
        PreparationStep::SetUp,
        PreparationStep::Link,
        PreparationStep::RunHook,
    ];
    for taken in steps.into_iter().take_while(|step| *step != until) {
        done(tx, taken);
    }
}

fn standing(tx: &Write<'_>) -> Option<PreparationState> {
    let preparing = of_workspace(&tx.state(), &"w".into()).unwrap();
    preparing.first().map(|preparing| preparing.state)
}

#[test]
fn each_step_is_recorded_before_its_worker_takes_it() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let preparing = begun(&tx);
    assert_eq!(preparing.claim, Some(CLAIM));
    assert_eq!(standing(&tx), Some(PreparationState::Starting));
    let first = report(&tx, FIRST, &PreparationEvent::Begun).unwrap();
    assert_eq!(
        (first.binding.claim, first.binding.worker.as_str()),
        (CLAIM, FIRST)
    );
    assert!(matches!(
        first.reply,
        Reply::Step {
            action: PreparationAction::SetUp { for_agent: true },
            advanced: true
        }
    ));
    assert_eq!(standing(&tx), Some(PreparationState::SettingUp));
    let repeated = reply(&tx, &PreparationEvent::Begun);
    assert!(matches!(
        repeated,
        Reply::Step {
            action: PreparationAction::SetUp { .. },
            advanced: false
        }
    ));
    let next = done(&tx, PreparationStep::SetUp);
    assert!(matches!(
        next,
        Reply::Step {
            action: PreparationAction::Link { .. },
            advanced: true
        }
    ));
    assert_eq!(standing(&tx), Some(PreparationState::Linking));
}

#[test]
fn the_last_step_forgets_the_preparation() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    begun(&tx);
    advance(&tx, PreparationStep::Queue);
    let end = done(&tx, PreparationStep::Queue);
    assert!(matches!(end, Reply::Ended(Ending::Prepared)));
    assert_eq!(standing(&tx), None);
}

#[test]
fn a_replaced_worker_no_longer_carries_the_preparation() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let preparing = begun(&tx);
    reply(&tx, &PreparationEvent::Begun);
    replace(&tx, preparing.id, &binding(FIRST), SECOND).unwrap();
    let step = PreparationStep::SetUp;
    let stale = report(&tx, FIRST, &PreparationEvent::Done { step, agent: None });
    let stale = stale.err().unwrap().to_string();
    assert!(stale.contains(FIRST), "{stale}");
    assert_eq!(standing(&tx), Some(PreparationState::SettingUp));
    let again = replace(&tx, preparing.id, &binding(FIRST), "operation/3").unwrap_err();
    assert!(again.to_string().contains("no longer"), "{again}");
    let repeated = report(&tx, SECOND, &PreparationEvent::Begun).unwrap();
    assert!(matches!(
        repeated.reply,
        Reply::Step {
            action: PreparationAction::SetUp { .. },
            advanced: false
        }
    ));
}

#[test]
fn a_lost_worker_leaves_the_step_it_stood_at_to_the_next() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let preparing = begun(&tx);
    advance(&tx, PreparationStep::Link);
    let lost = binding(FIRST);
    let stale = recover(
        &tx,
        (preparing.id, &preparing.workspace),
        &binding(SECOND),
        false,
    )
    .unwrap_err();
    assert!(stale.to_string().contains(SECOND), "{stale}");
    for _ in 0..2 {
        let recovered = recover(&tx, (preparing.id, &preparing.workspace), &lost, false).unwrap();
        assert!(matches!(recovered, Recovered::Repeats));
        assert_eq!(standing(&tx), Some(PreparationState::Linking));
    }
}

#[test]
fn a_lost_worker_after_a_cancel_stops_the_preparation() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let preparing = begun(&tx);
    advance(&tx, PreparationStep::SetUp);
    assert_eq!(cancel(&tx, "operation").unwrap(), Some(true));
    let recovered = recover(
        &tx,
        (preparing.id, &preparing.workspace),
        &binding(FIRST),
        false,
    )
    .unwrap();
    assert!(matches!(recovered, Recovered::Advanced));
    assert_eq!(standing(&tx), Some(PreparationState::Deferring));
    replace(&tx, preparing.id, &binding(FIRST), SECOND).unwrap();
    let deferring = report(&tx, SECOND, &PreparationEvent::Begun).unwrap();
    assert!(matches!(
        deferring.reply,
        Reply::Step {
            action: PreparationAction::Defer { .. },
            advanced: false
        }
    ));
}

#[test]
fn a_worker_lost_after_it_queued_the_agent_leaves_the_workspace_prepared() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let preparing = begun(&tx);
    advance(&tx, PreparationStep::Queue);
    let lost = binding(FIRST);
    let before = recover(&tx, (preparing.id, &preparing.workspace), &lost, false).unwrap();
    assert!(matches!(before, Recovered::Repeats), "no agent is queued");
    let after = recover(&tx, (preparing.id, &preparing.workspace), &lost, true).unwrap();
    assert!(matches!(after, Recovered::Ended(Ending::Prepared)));
    assert_eq!(standing(&tx), None);
    let forgotten = recover(&tx, (preparing.id, &preparing.workspace), &lost, true).unwrap();
    assert!(
        matches!(forgotten, Recovered::Ended(Ending::Failed(_))),
        "its end was decided before"
    );
}

#[test]
fn a_request_no_running_preparation_covers_gets_a_preparation_of_its_own() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let first = begun(&tx);
    let claim = ClaimId::new(2);
    seeds::claim(&tx, step_claim(claim));
    let second = begin(&tx, &first.workspace, unassigned(), (None, false), claim).unwrap();
    assert_ne!(
        second.id, first.id,
        "an agent's launch is its request's own"
    );
    let recorded = of_workspace(&tx.state(), &first.workspace).unwrap();
    let mut ids: Vec<_> = recorded.iter().map(|preparing| preparing.id).collect();
    ids.sort();
    assert_eq!(ids, [first.id, second.id]);
}

#[test]
fn a_request_follows_the_operation_of_a_preparation_that_covers_it() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let running = begun(&tx);
    let setup: StoredSteps = Preparation {
        setup: true,
        ..nothing()
    }
    .into();
    let asked = Asked {
        steps: &setup,
        asker: None,
        worktree: None,
    };
    let followed = covering_operation(&tx.state(), &running.workspace, asked).unwrap();
    assert_eq!(followed.as_deref(), Some("operation"));
    reply(&tx, &PreparationEvent::Begun);
    replace(&tx, running.id, &binding(FIRST), SECOND).unwrap();
    let followed = covering_operation(&tx.state(), &running.workspace, asked).unwrap();
    assert_eq!(
        followed.as_deref(),
        Some("operation"),
        "whichever worker carries it out"
    );
    let step = PreparationStep::SetUp;
    (report(&tx, SECOND, &PreparationEvent::Done { step, agent: None })).unwrap();
    let followed = covering_operation(&tx.state(), &running.workspace, asked).unwrap();
    assert_eq!(followed, None, "its setup is over");
}

#[test]
fn a_cancel_is_recorded_and_stops_the_preparation_at_its_next_report() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    begun(&tx);
    reply(&tx, &PreparationEvent::Begun);
    assert_eq!(cancel(&tx, "another").unwrap(), None);
    assert_eq!(cancel(&tx, "operation").unwrap(), Some(true));
    let failed = PreparationEvent::Failed {
        step: PreparationStep::SetUp,
        failure: Failure::Failed {
            message: "the operation was cancelled".to_owned(),
        },
    };
    let deferring = reply(&tx, &failed);
    assert!(matches!(
        deferring,
        Reply::Step {
            action: PreparationAction::Defer { .. },
            advanced: true
        }
    ));
    let end = done(&tx, PreparationStep::Defer);
    let Reply::Ended(Ending::Failed(failure)) = end else {
        panic!("a cancelled setup ends the preparation failed");
    };
    assert_eq!(failure.message(), Some("the operation was cancelled"));
    assert_eq!(standing(&tx), None);
}

#[test]
fn a_worker_is_assigned_once_under_the_claim_of_its_preparation() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let workspace = seeds::ready_workspace(&tx, "repo", "w", "fix").unwrap();
    seeds::claim(&tx, step_claim(CLAIM));
    let begun = begin(&tx, &workspace.id, unassigned(), (None, false), CLAIM).unwrap();
    let other = assign(&tx, begun.id, ClaimId::new(2), "operation").unwrap_err();
    assert!(other.to_string().contains("claim"), "{other}");
    assign(&tx, begun.id, CLAIM, "operation").unwrap();
    let second = assign(&tx, begun.id, CLAIM, "another").unwrap_err();
    assert!(second.to_string().contains("already"), "{second}");
}

fn cut_off_at_queuing() -> (rusqlite::Connection, Preparing) {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let preparing = begun(&tx);
    advance(&tx, PreparationStep::Queue);
    assert!(
        (restart(&tx, preparing.id, ClaimId::new(2), false).unwrap()).is_none(),
        "this run carries it out"
    );
    tx.commit().unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    seeds::release_claim(&tx, CLAIM);
    tx.commit().unwrap();
    (db, preparing)
}

#[test]
fn a_restart_recovers_a_cut_off_preparation_under_a_new_claim() {
    let (mut db, preparing) = cut_off_at_queuing();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let next = ClaimId::new(2);
    seeds::claim(&tx, step_claim(next));
    let Some(Restarted::Resumed(resumed)) = restart(&tx, preparing.id, next, false).unwrap() else {
        panic!("the cut-off preparation resumes");
    };
    assert_eq!(
        (resumed.claim, resumed.state, resumed.record.worker.clone()),
        (Some(next), PreparationState::Queuing, None)
    );
    assert!(resumed.record.resumed);
    let stale = report(&tx, FIRST, &PreparationEvent::Begun).err().unwrap();
    assert!(stale.to_string().contains(FIRST), "{stale}");
}

#[test]
fn a_restart_after_the_agent_was_queued_leaves_the_workspace_prepared() {
    let (mut db, preparing) = cut_off_at_queuing();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let next = ClaimId::new(2);
    seeds::claim(&tx, step_claim(next));
    let taken = restart(&tx, preparing.id, next, true).unwrap();
    assert!(matches!(taken, Some(Restarted::Ended(Ending::Prepared))));
    assert_eq!(standing(&tx), None);
}

#[test]
fn a_preparation_whose_space_went_with_its_record_ends_as_removed() {
    let failure = |forget_space: bool| {
        let mut db = migrated_with(crate::migrations::TESTED).unwrap();
        let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
        let preparing = begun(&tx);
        // A removal's commit takes the preparation with the space.
        forget(&tx, preparing.id);
        if forget_space {
            seeds::forget_space(&tx, &preparing.workspace).unwrap();
        }
        let recovered = recover(
            &tx,
            (preparing.id, &preparing.workspace),
            &binding(FIRST),
            false,
        );
        match recovered.unwrap() {
            Recovered::Ended(Ending::Failed(failure)) => failure,
            recovered => panic!("{recovered:?}"),
        }
    };
    let removed = failure(true);
    assert!(matches!(removed, Failure::Removed { .. }), "{removed:?}");
    let lost = failure(false);
    let message = lost.message().unwrap_or_default();
    assert!(message.contains("ended without its worker"), "{lost:?}");
}
