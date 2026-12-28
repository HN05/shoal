use std::sync::Arc;

use shoal_store::test_support::unsynced_store_with;

use super::{Claim, ClaimKind, ClaimMode, Claims, Wanted};
use crate::signals::Signals;
use crate::slow_record::test_support::waits_beside;
use shoal_core::test_support::stalls::guard;
use shoal_store::test_support::refusals::{self, Refusal};
use tokio::sync::Notify;

async fn claims() -> (tempfile::TempDir, Claims) {
    let dir = tempfile::tempdir().unwrap();
    let store = unsynced_store_with(dir.path().join("state.sqlite"), crate::migrations::TESTED)
        .await
        .unwrap();
    (dir, Claims::new(store, Arc::new(Signals::default())))
}

fn items(subjects: &[&str]) -> Wanted {
    Wanted::exclusive(ClaimKind::SpaceItems, subjects)
}

#[test]
fn only_shared_claims_share_a_subject() {
    use ClaimMode::{Exclusive, Shared};

    assert!(!Shared.conflicts_with(Shared));
    assert!(Shared.conflicts_with(Exclusive));
    assert!(Exclusive.conflicts_with(Shared));
    assert!(Exclusive.conflicts_with(Exclusive));
}

#[tokio::test]
async fn a_claim_takes_all_its_subjects_or_none() {
    let (_dir, claims) = claims().await;
    let held = claims.try_take(items(&["a", "b"])).await.unwrap();

    assert!(held.is_some());
    assert!(claims.try_take(items(&["b", "c"])).await.unwrap().is_none());
    // `c` was not taken by the refused claim.
    assert!(claims.try_take(items(&["c"])).await.unwrap().is_some());
}

#[tokio::test]
async fn claims_of_other_kinds_do_not_conflict() {
    let (_dir, claims) = claims().await;
    let _held = claims.try_take(items(&["a"])).await.unwrap().unwrap();

    let other = Wanted::exclusive(ClaimKind::Creation, ["a"]);
    assert!(claims.try_take(other).await.unwrap().is_some());
}

#[tokio::test]
async fn shared_claims_exclude_an_exclusive_one() {
    let (_dir, claims) = claims().await;
    let shared = |subjects| Wanted::of(ClaimKind::SpaceResources, ClaimMode::Shared, subjects);
    let first = claims.try_take(shared(["a"])).await.unwrap().unwrap();
    let second = claims.try_take(shared(["a"])).await.unwrap().unwrap();
    let exclusive = Wanted::exclusive(ClaimKind::SpaceResources, ["a"]);

    assert!(claims.try_take(exclusive.clone()).await.unwrap().is_none());
    first.release().await.unwrap();
    assert!(claims.try_take(exclusive.clone()).await.unwrap().is_none());
    second.release().await.unwrap();
    assert!(claims.try_take(exclusive).await.unwrap().is_some());
}

async fn assert_skips_retry(claims: &Claims, waiting: impl Future) {
    tokio::select! {
        _ = waiting => panic!("completed with a conflicting claim"),
        _ = guard("a refused claim", claims.refused.notified()) => panic!("retried the write with a conflicting claim"),
        _ = claims.skipped_retry.notified() => {}
    }
}

#[tokio::test]
async fn a_take_skips_unrelated_releases_until_all_subjects_are_free() {
    let (_dir, claims) = claims().await;
    let first = claims.take(items(&["a"])).await.unwrap();
    let second = claims.take(items(&["b"])).await.unwrap();
    let unrelated = claims.take(items(&["c"])).await.unwrap();
    let waiting = claims.take(items(&["a", "b"]));
    tokio::pin!(waiting);

    tokio::select! {
        _ = &mut waiting => panic!("took a claim another holds"),
        _ = guard("a refused claim", claims.refused.notified()) => {}
    }
    unrelated.release().await.unwrap();
    assert_skips_retry(&claims, &mut waiting).await;
    first.release().await.unwrap();
    assert_skips_retry(&claims, &mut waiting).await;
    second.release().await.unwrap();

    drop(waiting.await.unwrap());
}

#[tokio::test]
async fn a_dropped_claim_is_released_before_what_follows_its_drop() {
    let (_dir, claims) = claims().await;
    drop(claims.try_take(items(&["a"])).await.unwrap().unwrap());

    assert!(claims.try_take(items(&["a"])).await.unwrap().is_some());
}

#[tokio::test]
async fn startup_releases_the_claims_of_earlier_runs() {
    let dir = tempfile::tempdir().unwrap();
    let store = unsynced_store_with(dir.path().join("state.sqlite"), crate::migrations::TESTED)
        .await
        .unwrap();
    let signals = Arc::new(Signals::default());
    let earlier = Claims::new(store.clone(), signals.clone());
    // As a crash leaves it: recorded, never released.
    std::mem::forget(earlier.try_take(items(&["a"])).await.unwrap().unwrap());
    let current = Claims::new(store, signals);
    let own = current.try_take(items(&["b"])).await.unwrap().unwrap();

    current.release_earlier_runs().await.unwrap();

    assert!(current.try_take(items(&["a"])).await.unwrap().is_some());
    assert!(current.try_take(items(&["b"])).await.unwrap().is_none());
    drop(own);
}

#[tokio::test]
async fn a_wait_for_creation_ends_once_its_claim_is_released() {
    let (_dir, claims) = claims().await;
    let gates = crate::gates::Gates::default();
    let repository = shoal_ids::repository_ids::RepositoryId::from("repo");
    let id = shoal_ids::worktree_ids::WorktreeId::from("workspace".to_owned());
    let creation = Wanted::exclusive(ClaimKind::Creation, [&id]);
    let creating = claims.try_take(creation).await.unwrap().unwrap();
    let _git = gates.lock_git(&repository).await;
    let waiting = claims.wait_for_creation(&id);
    tokio::pin!(waiting);

    tokio::select! {
        _ = &mut waiting => panic!("a wait for creation ended while it ran"),
        _ = guard("a refused claim", claims.refused.notified()) => {}
    }
    creating.release().await.unwrap();

    waiting.await.unwrap();
}

#[tokio::test]
async fn an_unclaimed_write_skips_an_unrelated_release() {
    let (_dir, claims) = claims().await;
    let held = claims.try_take(items(&["a"])).await.unwrap().unwrap();
    let unrelated = claims
        .take(Wanted::exclusive(ClaimKind::Creation, ["a"]))
        .await
        .unwrap();
    let writing = claims.write_unclaimed(items(&["a"]), |tx| {
        Ok(super::records::held(
            &tx.state(),
            ClaimKind::SpaceItems,
            "a",
        ))
    });
    tokio::pin!(writing);

    tokio::select! {
        _ = &mut writing => panic!("wrote while a conflicting claim held its subject"),
        _ = guard("a refused claim", claims.refused.notified()) => {}
    }
    unrelated.release().await.unwrap();
    assert_skips_retry(&claims, &mut writing).await;
    held.release().await.unwrap();

    assert!(
        !writing.await.unwrap(),
        "the write ran once the claim was released"
    );
}

#[tokio::test]
async fn a_take_its_caller_stopped_waiting_for_leaves_nothing_claimed() {
    let (_dir, claims) = claims().await;

    shoal_core::test_support::assert_pending(claims.try_take(items(&["a"]))).await;

    drop(claims.take(items(&["a"])).await.unwrap());
}

#[tokio::test]
async fn a_release_its_caller_stopped_waiting_for_still_releases() {
    let (_dir, claims) = claims().await;
    let held = claims.try_take(items(&["a"])).await.unwrap().unwrap();

    shoal_core::test_support::assert_pending(held.release()).await;

    drop(claims.take(items(&["a"])).await.unwrap());
}

#[tokio::test]
async fn a_unit_tallies_its_wait_for_a_claim_and_its_hold() {
    use shoal_protocol::profile::{self, Kind};
    use std::time::Duration;
    let (_dir, claims) = claims().await;
    let held = claims.try_take(items(&["a"])).await.unwrap().unwrap();
    let work = async {
        let waiting = claims.take(items(&["a"]));
        tokio::pin!(waiting);
        tokio::select! {
            _ = &mut waiting => panic!("took a claim another holds"),
            _ = guard("a refused claim", claims.refused.notified()) => {}
        }
        held.release().await.unwrap();
        waiting.await.unwrap().release().await.unwrap();
    };

    let ((), tally) = profile::within(&None, work).await;

    assert!(tally.total(Kind::GateWait) > Duration::ZERO);
    assert!(tally.total(Kind::GateHold) > Duration::ZERO);
}

/// What a request shows that waits through `waits` for the creation claim on
/// `a`, which a pass takes as `taken` says.
async fn waits_for_creation_held(
    claims: &Claims,
    taken: impl Future<Output = Claim>,
    waits: impl Future<Output = ()>,
) -> String {
    let held = Notify::new();
    let holds = async {
        let _claim = taken.await;
        held.notify_one();
        std::future::pending().await
    };
    let waits = async {
        held.notified().await;
        waits.await;
        panic!("the claim was released")
    };
    waits_beside(holds, waits, claims.refused.notified())
        .await
        .to_string()
}

#[tokio::test(start_paused = true)]
async fn a_unit_that_waits_for_a_claim_names_the_unit_that_holds_it() {
    let creation = || Wanted::exclusive(ClaimKind::Creation, ["a"]);
    let held_by_the_pass = "creation, held by pass removal";

    let (_dir, first) = claims().await;
    let taken = async { first.take(creation()).await.unwrap() };
    let takes = async { drop(first.take(creation()).await.unwrap()) };
    let shown = waits_for_creation_held(&first, taken, takes).await;
    assert_eq!(shown, held_by_the_pass);

    let (_dir, second) = claims().await;
    let worktree = "a".into();
    let taken = async {
        let recorded = second.try_take_recorded(creation(), |_, _| Ok(Some(())));
        recorded.await.unwrap().expect("the claim is free").0
    };
    let follows = async { second.wait_for_creation(&worktree).await.unwrap() };
    let shown = waits_for_creation_held(&second, taken, follows).await;
    assert_eq!(shown, held_by_the_pass);

    let (_dir, third) = claims().await;
    let _unnamed = third.take(creation()).await.unwrap();
    let elsewhere = Wanted::exclusive(ClaimKind::Creation, ["b"]);
    let taken = async { third.take(elsewhere).await.unwrap() };
    let takes = async { drop(third.take(creation()).await.unwrap()) };
    let shown = waits_for_creation_held(&third, taken, takes).await;
    assert_eq!(shown, "creation");
}

#[tokio::test]
async fn a_recorded_take_claims_only_when_its_record_does() {
    let (_dir, claims) = claims().await;
    let refused = claims.try_take_recorded(items(&["a"]), |_, _| Ok(None::<()>));
    assert!(refused.await.unwrap().is_none());
    // The refused record left `a` unclaimed.
    let recorded = claims.try_take_recorded(items(&["a"]), |_, id| Ok(Some(id)));
    let (held, id) = recorded.await.unwrap().unwrap();
    assert_eq!(held.id(), id);
    assert!(claims.try_take(items(&["a"])).await.unwrap().is_none());
}

/// Refuse every change to a claim, as a full disk refuses the store's
/// writes, or stop refusing them.
async fn refuse_releases(claims: &Claims, refusing: bool) {
    let full = Refusal::of(&["claims"], "database or disk is full");
    match refusing {
        true => full.impose_in(&claims.store).await,
        false => refusals::lift_in(&claims.store).await,
    }
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_release_the_store_refused_is_stored_once_it_writes_again() {
    let (_dir, claims) = claims().await;
    let held = claims.try_take(items(&["a"])).await.unwrap().unwrap();
    refuse_releases(&claims, true).await;

    assert!(held.release().await.is_err());
    let waiting = claims.take(items(&["a"]));
    tokio::pin!(waiting);
    tokio::select! {
        _ = &mut waiting => panic!("took a claim whose release the store refused"),
        _ = claims.refused.notified() => {}
    }
    refuse_releases(&claims, false).await;

    drop(waiting.await.unwrap());
}

#[tokio::test]
async fn the_holder_of_a_subject_is_the_claim_of_its_kind() {
    let (_dir, claims) = claims().await;
    let _items = claims.try_take(items(&["a"])).await.unwrap().unwrap();
    let step = Wanted::exclusive(ClaimKind::OperationStep, ["a"]);
    let step = claims.try_take(step).await.unwrap().unwrap();
    let holder = |subject: &'static str| {
        claims.store.read(move |db| {
            Ok(super::records::holder(
                db.state(),
                ClaimKind::OperationStep,
                subject,
            ))
        })
    };

    assert_eq!(holder("a").await.unwrap(), Some(step.id()));
    assert_eq!(holder("b").await.unwrap(), None);
}

#[tokio::test]
async fn an_unclaimed_creation_wait_ignores_unrelated_git_work() -> anyhow::Result<()> {
    let (_dir, claims) = claims().await;
    let gates = crate::gates::Gates::default();
    let _git = gates.lock_git(&"repo".into()).await;
    guard(
        "the creation wait",
        claims.wait_for_creation(&"workspace".into()),
    )
    .await?;
    Ok(())
}
