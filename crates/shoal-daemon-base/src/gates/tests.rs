use super::Gates;

#[tokio::test]
async fn pr_gates_exclude_only_the_same_workspace() {
    let gates = Gates::default();
    let held = gates.lock_prs(["a", "b"]).await;
    assert!(gates.try_lock_prs(["c"]).is_some());
    assert!(gates.try_lock_prs(["b"]).is_none());
    assert!(gates.try_lock_prs(["c", "a"]).is_none());
    drop(held);
    assert!(gates.try_lock_prs(["a", "b", "c"]).is_some());
}

#[tokio::test]
async fn unused_gates_are_forgotten() {
    let gates = Gates::default();
    let held = gates.lock_prs(["a"]).await;
    drop(gates.lock_prs(["b", "c"]).await);
    assert!(gates.try_lock_prs(["a"]).is_none());
    assert_eq!(gates.pr_gates_in_use(), 1);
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
