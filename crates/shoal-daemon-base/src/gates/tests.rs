use super::Gates;
use crate::slow_record::test_support::waits_beside;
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

#[tokio::test(start_paused = true)]
async fn a_slow_git_wait_names_the_holder_and_keeps_its_place() {
    use crate::slow_record::{SlowRecord, Unit};
    use shoal_protocol::slow_units::UnitKind;
    use std::time::Duration;

    let gates = Gates::default();
    let record = SlowRecord::default();
    let repo = RepositoryId::from("repo");
    let held = record.pass("seed build", gates.lock_git(&repo)).await;
    let unit = Unit::new(UnitKind::Request, "request_review");
    unit.learned.set("reviewed".into());
    let waiting = record.timed(unit, &None, gates.lock_git(&repo));
    tokio::pin!(waiting);
    assert!(futures_util::poll!(&mut waiting).is_pending());
    tokio::time::advance(Duration::from_secs(59)).await;
    assert!(futures_util::poll!(&mut waiting).is_pending());
    assert!(gates.slow_waits(|_| true).is_empty());

    let second = record.pass("checkout sync", gates.lock_git(&repo));
    tokio::pin!(second);
    assert!(futures_util::poll!(&mut second).is_pending());
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(futures_util::poll!(&mut waiting).is_pending());
    assert!(gates.slow_waits(|_| false).is_empty());
    let waits = gates.slow_waits(|id| id.as_str() == "reviewed");
    assert_eq!(waits.len(), 1);
    assert_eq!(waits[0].subject, "request_review still waiting");
    assert_eq!(waits[0].total_ms, 61_000.0);
    assert_eq!(
        waits[0].steps[0].source,
        "git held by pass seed build for 1m 1s"
    );
    drop(held);
    assert!(futures_util::poll!(&mut second).is_pending());
    let acquired = waiting.await;
    assert!(gates.slow_waits(|_| true).is_empty());
    let finished = record.newest_first();
    assert_eq!(finished[0].steps, waits[0].steps);

    tokio::time::advance(Duration::from_secs(60)).await;
    assert!(futures_util::poll!(&mut second).is_pending());
    let waits = gates.slow_waits(|_| true);
    assert_eq!(
        waits[0].steps[0].source,
        "git held by request request_review for 1m 0s"
    );
    drop(acquired);
    drop(second.await);
    assert!(gates.slow_waits(|_| true).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_wait_for_a_try_locked_gate_disappears() {
    use crate::slow_record::SlowRecord;
    let gates = Gates::default();
    let record = SlowRecord::default();
    let repo = RepositoryId::from("repo");
    let _held = record
        .pass("cleanup", async { gates.try_lock_git(&repo).unwrap() })
        .await;
    let mut waiting = Box::pin(record.pass("checkout sync", gates.lock_git(&repo)));
    assert!(futures_util::poll!(&mut waiting).is_pending());
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    assert!(futures_util::poll!(&mut waiting).is_pending());
    let waits = gates.slow_waits(|_| true);
    assert_eq!(
        waits[0].steps[0].source,
        "git held by pass cleanup for 1m 0s"
    );
    drop(waiting);
    assert!(gates.slow_waits(|_| true).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_timed_out_request_keeps_the_holder_in_its_slow_record() {
    use crate::slow_record::SlowRecord;
    use std::time::Duration;

    let gates = Gates::default();
    let record = SlowRecord::default();
    let repo = RepositoryId::from("repo");
    let _held = record.pass("cleanup", gates.lock_git(&repo)).await;
    let request = tokio::time::timeout(Duration::from_secs(90), gates.lock_git(&repo));
    assert!(record.pass("checkout sync", request).await.is_err());
    assert!(gates.slow_waits(|_| true).is_empty());
    let slow = record.newest_first();
    assert_eq!(slow[0].steps[0].ms, 90_000.0);
    let source = &slow[0].steps[0].source;
    assert!(source.contains("git held by pass cleanup"), "{source}");
}

#[tokio::test(start_paused = true)]
async fn a_unit_that_waits_for_a_gate_shows_the_unit_that_holds_it() {
    let gates = Gates::default();
    let repository = RepositoryId::from("repo");
    let locks = async || {
        let _held = gates.lock_git(&repository).await;
        std::future::pending().await
    };

    let waits = waits_beside(locks(), locks(), async {}).await;

    assert_eq!(waits.to_string(), "git, held by pass removal");
}
