use shoal_store::claims::{ClaimKind, ClaimMode, StoredClaim};
use shoal_store::test_support::{migrated_with, seeds, write_with};

use super::*;
use crate::merges::decide::Facts;
use crate::merges::tests::{landed, origin, planned, record};

const CLAIM: ClaimId = ClaimId::new(1);
/// The first worker of the operation `operation`, and its replacement.
const FIRST: &str = "operation/1";
const SECOND: &str = "operation/2";

fn binding(worker: &str) -> Binding {
    Binding {
        claim: CLAIM,
        worker: worker.to_owned(),
    }
}

/// Record a merge of the ready workspace `w`, claimed under [`CLAIM`] and
/// carried out by [`FIRST`].
fn begun(tx: &Write<'_>) -> Merging {
    let workspace = seeds::ready_workspace(tx, "repo", "w", "fix").unwrap();
    seeds::claim(tx, step_claim(CLAIM));
    let unassigned = MergeRecord {
        worker: None,
        ..record()
    };
    let begun = begin(tx, &workspace.id, unassigned, CLAIM).unwrap();
    assign(tx, begun.id, CLAIM, "operation").unwrap();
    replace(tx, begun.id, &binding("operation"), FIRST).unwrap();
    begun
}

fn step_claim(id: ClaimId) -> StoredClaim {
    StoredClaim {
        id,
        kind: ClaimKind::OperationStep,
        mode: ClaimMode::Exclusive,
        subjects: vec![format!("merge:{}", i64::from(id))],
        daemon_run: "run".to_owned(),
    }
}

fn standing(tx: &Write<'_>) -> Option<(MergeState, MergeRecord)> {
    let merges = all(&tx.state()).unwrap();
    merges
        .first()
        .map(|merging| (merging.state, merging.record.clone()))
}

/// Have [`FIRST`]'s merge execution plan a merge that pushes, then report
/// that the merge landed.
fn merged(tx: &Write<'_>) -> Reply {
    plan(tx, FIRST, &"w".into(), &planned(Some(origin()))).unwrap();
    let merged = Box::new(landed(&planned(Some(origin()))));
    report(tx, FIRST, &MergeEvent::Merged { merged }, &Facts::default())
        .unwrap()
        .reply
}

#[test]
fn each_step_is_recorded_before_its_worker_takes_it() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    begun(&tx);

    let first = report(&tx, FIRST, &MergeEvent::Begun, &Facts::default()).unwrap();
    let Reply::Step { action, advanced } = first.reply else {
        panic!("the merge ended at once");
    };
    assert!(matches!(action, MergeAction::Merge) && !advanced);

    let Reply::Step { action, advanced } = merged(&tx) else {
        panic!("the merge ended before its push");
    };
    let MergeAction::Push { path, commit, .. } = action else {
        panic!("the merge took {action:?} after it merged");
    };
    assert!(advanced);
    assert!(path.ends_with("w"), "{}", path.display());
    assert_eq!(commit, landed(&planned(None)).commit);
    let (state, record) = standing(&tx).unwrap();
    assert_eq!(state, MergeState::Pushing);
    let pushing = pending_pushes_in(&tx.state(), &"repo-1".into()).unwrap();
    assert_eq!(pushing, [SpaceId::from("w")]);
    assert!(record.merged.is_some() && record.planned.is_some());

    let Reply::Ended { ending, .. } = report(&tx, FIRST, &MergeEvent::Pushed, &Facts::default())
        .unwrap()
        .reply
    else {
        panic!("the push did not end the merge");
    };
    assert!(matches!(ending, Ending::Merged(merged) if merged.pushed_to.is_some()));
    assert!(standing(&tx).is_none());
}

#[test]
fn a_replaced_worker_is_refused_and_its_replacement_goes_on() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let merging = begun(&tx);
    merged(&tx);

    let lost = Facts::default();
    let recovered = recover(&tx, merging.id, &binding(FIRST), &lost).unwrap();
    replace(&tx, merging.id, &binding(FIRST), SECOND).unwrap();

    assert!(matches!(recovered, Recovered::Repeats));
    assert!(report(&tx, FIRST, &MergeEvent::Pushed, &Facts::default()).is_err());
    let pushed = report(&tx, SECOND, &MergeEvent::Pushed, &Facts::default()).unwrap();
    assert!(matches!(pushed.reply, Reply::Ended { .. }));
}

#[test]
fn a_restart_recovers_a_cut_off_merge_under_a_new_claim() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let merging = begun(&tx);
    plan(&tx, FIRST, &"w".into(), &planned(None)).unwrap();
    let unknown = Facts::default();
    let claimed = restart(&tx, merging.id, ClaimId::new(2), &unknown).unwrap();
    assert!(claimed.is_none(), "this run carries it out");
    tx.commit().unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    seeds::release_claim(&tx, CLAIM);
    tx.commit().unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let next = ClaimId::new(2);
    seeds::claim(&tx, step_claim(next));
    let facts = Facts {
        landed: Some(landed(&planned(None))),
        published: false,
    };

    let restarted = restart(&tx, merging.id, next, &facts).unwrap();

    let Some(Applied::Ended(Ending::Merged(merged))) = restarted else {
        panic!("the restart did not end the merge the default branch holds");
    };
    assert_eq!(merged.commit, landed(&planned(None)).commit);
    assert!(standing(&tx).is_none());
}

#[test]
fn a_cancel_names_the_merge_by_its_operation() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    begun(&tx);

    let elsewhere = plan(&tx, FIRST, &"other".into(), &planned(None));
    assert!(
        elsewhere.is_err(),
        "the plan of another workspace was recorded"
    );
    assert_eq!(cancel(&tx, "elsewhere").unwrap(), None);
    assert_eq!(cancel(&tx, "operation").unwrap(), Some(true));
    let (_, record) = standing(&tx).unwrap();
    assert!(record.cancelled);
    assert!(plan(&tx, FIRST, &"w".into(), &planned(None)).is_err());
}
