use std::collections::HashSet;

use serde_json::json;
use shoal_ids::execution_ids::ExecutionId;

use crate::stand_in::Fixture;

#[tokio::test]
async fn a_job_the_forge_said_our_runner_took_awaits_no_taker_after_a_restart() {
    let fixture = Fixture::new("").await;
    let job = serde_json::from_value(json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    let execution = Some(ExecutionId::generate());
    let claim = fixture.record_claim("claimed", &job, None, execution).await;
    // The forge no longer lists its handle among the waiting jobs.
    let listed = HashSet::new();
    assert!(super::awaits_taker(&claim, &listed));

    fixture.runner.record_job_taken(&claim.id).await.unwrap();

    let restarted = fixture.restarted().await;
    let jobs = restarted.claimed_jobs().await.unwrap();
    assert!(jobs[0].taken);
    assert!(!super::awaits_taker(&jobs[0], &listed));
}
