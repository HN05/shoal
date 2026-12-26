//! Claims of admitted jobs that would wait without an end.
use futures_util::FutureExt as _;
use shoal_core::test_support::stalls::guard;
use shoal_repositories::seed::state::Progress;
use shoal_runner::jobs::CLAIM_LIMIT;
use std::time::Duration;

use super::{
    HELD_LAUNCHES, LAUNCHED, LAUNCHED_WRAPPERS, alerts, claim_job, finish_ended_jobs, fixture, job,
    job_entries, refresh_waiting_jobs, the_admitted_job, workspace_a_restart_caught_preparing,
};
use crate::daemon::{notifications::AlertKind, test_support::reopen};

/// The seed build waits in the queue for memory the job may hold.
#[tokio::test]
async fn a_job_claimed_after_a_restart_starts_while_a_seed_build_waits() {
    let fixture = fixture(vec![job("h1", 4, 1)], "").await;
    let cache =
        "setup.caches = ['out']\n[caches.out]\naccess = 'copy'\nwarm = ['true']\npaths = ['out']\n";
    (fixture.manager)
        .write_local_config(&fixture.repository, Some(cache.into()))
        .await
        .unwrap();
    let interrupted = workspace_a_restart_caught_preparing(&fixture).await;
    let manager = reopen(&fixture.manager).await;
    let path = fixture.manager.runner.jobs().path.lock().unwrap().clone();
    *manager.runner.jobs().path.lock().unwrap() = path;
    finish_ended_jobs(&manager).await;
    let removed = manager.spaces.workspace_by_id(&interrupted.id).await;
    assert!(removed.is_err(), "{removed:?}");
    let entry = the_admitted_job(&manager).await;

    let building = manager.clone();
    let building =
        tokio::spawn(async move { building.repositories.refresh_seeds(&*building).await });
    let pending = async {
        let seeds = manager.repositories.seeds();
        let behind = [("out".to_owned(), Progress::Behind)];
        while seeds.progresses(&fixture.repository) != behind {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    guard("the pending seed build", pending).await;
    guard("the claim", claim_job(&manager, &entry)).await;

    let claimed = manager.runner.claimed_jobs().await.unwrap();
    assert_eq!(claimed.len(), 1);
    assert!(claimed[0].execution_id.is_some(), "{claimed:?}");
    LAUNCHED.lock().unwrap().remove(&claimed[0].space_id);
    building.abort();
}

#[tokio::test]
async fn a_claim_that_hangs_ends_and_gives_its_memory_back() {
    let fixture = fixture(vec![job("h1", 4, 1)], "").await;
    let manager = &fixture.manager;
    let entry = the_admitted_job(manager).await;

    // The claim waits for the admission gate once its workspace is checked out.
    let gate = manager.agents.claim_admission().await.unwrap();
    let (claiming, claimed) = (manager.clone(), entry.clone());
    let claim = tokio::spawn(async move { claim_job(&claiming, &claimed).await });
    let checked_out = async {
        loop {
            let claimed = manager.runner.claimed_jobs().await.unwrap();
            if let [claimed] = claimed.as_slice() {
                let workspace = manager.spaces.workspace_by_id(&claimed.space_id).await;
                if workspace.is_ok_and(|workspace| !workspace.checkout.is_pending()) {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    guard("the checkout", checked_out).await;
    tokio::time::pause();
    tokio::time::advance(CLAIM_LIMIT).await;
    tokio::time::resume();
    guard("the claim's end", claim).await.unwrap();
    drop(gate);

    let loads = manager.runner.job_loads(&**manager).await.unwrap();
    assert!(loads.is_empty(), "{loads:?}");
    let told = alerts(manager, AlertKind::RunnerFailed).await;
    assert!(
        told.iter().any(|told| told.contains("within 10 minutes")),
        "{told:?}"
    );
    finish_ended_jobs(manager).await;
    assert!(manager.runner.claimed_jobs().await.unwrap().is_empty());
    let space = entry.space_id.unwrap();
    assert!(manager.spaces.workspace_by_id(&space).await.is_err());
    // The forge still lists it, but the runner leaves it to others.
    refresh_waiting_jobs(manager).await;
    assert!(job_entries(manager).await.is_empty());
}

#[tokio::test]
async fn a_launch_the_limit_falls_in_still_finishes() {
    let fixture = fixture(vec![job("h1", 4, 1)], "").await;
    let manager = &fixture.manager;
    let entry = the_admitted_job(manager).await;
    let space = entry.space().unwrap().clone();
    HELD_LAUNCHES.lock().unwrap().insert(space.clone());
    let mut claim = std::pin::pin!(claim_job(manager, &entry));
    let launching = async {
        while !LAUNCHED_WRAPPERS.lock().unwrap().contains_key(&space) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::select! {
        () = &mut claim => panic!("the claim ended before its launch"),
        () = guard("the launch", launching) => {}
    }

    tokio::time::pause();
    // Set after the claim's own limit, so that has passed once this has.
    tokio::time::sleep(CLAIM_LIMIT).await;
    tokio::time::resume();
    assert!(claim.as_mut().now_or_never().is_none());
    HELD_LAUNCHES.lock().unwrap().remove(&space);
    guard("the claim's end", claim).await;

    let claimed = manager.runner.claimed_jobs().await.unwrap();
    assert!(claimed[0].execution_id.is_some(), "{claimed:?}");
    let told = alerts(manager, AlertKind::RunnerFailed).await;
    assert!(told.is_empty(), "{told:?}");
    LAUNCHED.lock().unwrap().remove(&space);
}
