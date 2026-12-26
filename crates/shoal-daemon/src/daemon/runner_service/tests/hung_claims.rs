//! Claims of admitted jobs that would wait without an end.
use shoal_core::test_support::stalls::guard;
use shoal_repositories::seed::state::Progress;
use std::time::Duration;

use super::{
    LAUNCHED, claim_job, finish_ended_jobs, fixture, job, the_admitted_job,
    workspace_a_restart_caught_preparing,
};
use crate::daemon::test_support::reopen;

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
