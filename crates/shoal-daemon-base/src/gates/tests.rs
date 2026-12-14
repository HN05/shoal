use super::Gates;
use shoal_ids::repository_ids::RepositoryId;

#[tokio::test]
async fn unused_gates_are_forgotten() {
    let gates = Gates::default();
    let (a, b) = (RepositoryId::from("a"), RepositoryId::from("b"));
    let held = gates.lock_git(&a).await;
    drop(gates.lock_git(&b).await);
    assert!(gates.try_lock_git(&a).is_none());
    assert_eq!(gates.git.len(), 1);
    drop(held);
}

#[tokio::test(start_paused = true)]
async fn a_unit_tallies_its_wait_for_a_gate_and_its_hold_by_gate_name() {
    use shoal_ids::repository_ids::RepositoryId;
    use shoal_protocol::profile::{self, Kind};
    use std::{sync::Arc, time::Duration};
    let gates = Arc::new(Gates::default());
    let repository = RepositoryId::from("repo");
    let other = gates.lock_git(&repository).await;
    let release = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        drop(other);
    });
    let work = async {
        let held = gates.lock_git(&repository).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        drop(held);
    };

    let ((), tally) = profile::within(&None, work).await;
    release.await.unwrap();

    assert_eq!(tally.total(Kind::GateWait), Duration::from_secs(5));
    assert_eq!(tally.total(Kind::GateHold), Duration::from_secs(2));
    let slowest: Vec<String> = (tally.slowest().into_iter())
        .map(|step| format!("{} {}", step.kind, step.source))
        .collect();
    assert_eq!(slowest, ["gate_wait git", "gate_hold git"]);
}

#[tokio::test]
async fn a_git_waiter_during_expiry_interrupts_pruning_before_its_first_poll() {
    let gates = Gates::default();
    let id = RepositoryId::from("a");
    let interrupt = gates.prune_interruption(&id);
    let _git = gates.try_lock_git(&id).unwrap();
    let mut waiter = std::pin::pin!(gates.lock_git(&id));
    assert!(futures_util::poll!(&mut waiter).is_pending());
    assert!(futures_util::poll!(std::pin::pin!(interrupt)).is_ready());
}

#[tokio::test]
async fn background_sync_and_unrelated_git_work_leave_pruning_alone() {
    let gates = Gates::default();
    let id = RepositoryId::from("a");
    let mut interrupt = std::pin::pin!(gates.prune_interruption(&id));
    let _fetch = gates.try_lock_fetch(&id).unwrap();
    let other = RepositoryId::from("b");
    let _git = gates.lock_git(&other).await;
    let mut unrelated = std::pin::pin!(gates.lock_git(&other));
    let mut background = std::pin::pin!(gates.lock_background_fetch(&id));
    assert!(futures_util::poll!(&mut unrelated).is_pending());
    assert!(futures_util::poll!(&mut background).is_pending());
    assert!(futures_util::poll!(&mut interrupt).is_pending());
    let mut moving = std::pin::pin!(gates.lock_fetch(&id));
    assert!(futures_util::poll!(&mut moving).is_pending());
    assert!(futures_util::poll!(&mut interrupt).is_ready());
}

#[tokio::test]
async fn a_checkpoint_writer_interrupts_pruning() {
    let gates = Gates::default();
    let id = RepositoryId::from("a");
    let interrupt = gates.prune_interruption(&id);
    let _refs = gates.lock_checkpoints().await;
    let mut writer = std::pin::pin!(gates.lock_checkpoints());
    assert!(futures_util::poll!(&mut writer).is_pending());
    assert!(futures_util::poll!(std::pin::pin!(interrupt)).is_ready());
}
