use serde_json::json;
use shoal_daemon_base::jobs::JobCost;

use super::*;
use crate::stand_in::Fixture;

fn queued(workflow: &str, name: &str) -> QueuedJob {
    serde_json::from_value(json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": name, "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": workflow, "commit": "abc", "trigger": "other"},
    }))
    .unwrap()
}

/// A claimed run `n` of `job` whose workspace reached `memory` at its peak.
async fn claimed(fixture: &Fixture, n: usize, job: &QueuedJob, memory: i64) -> ClaimedJob {
    let workspace = fixture.record_workspace(&format!("ci-{n}")).await;
    let claimed = ClaimedJob {
        id: format!("job-{n}").into(),
        repository_id: fixture.repository().clone(),
        workspace_id: workspace,
        execution_id: None,
        launched_at: None,
        job: job.clone(),
        runner_id: None,
        taken: false,
    };
    let mut claim = records::Claim::new(claimed.clone(), UnixTime::from_seconds(0));
    claim.peak_memory = Some(u64::try_from(memory).unwrap());
    (fixture.runner.store)
        .write(move |tx| records::add(tx, &claim))
        .await
        .unwrap();
    claimed
}

const GIB: i64 = 1 << 30;

/// Record that runs of `job` ended with the peaks `memory`, the last one
/// latest, numbering them from `first`.
async fn end_runs(fixture: &Fixture, first: usize, job: &QueuedJob, memory: &[i64]) {
    for (n, memory) in memory.iter().enumerate() {
        let claimed = claimed(fixture, first + n, job, *memory).await;
        fixture.runner.record_job_usage(&claimed).await.unwrap();
        // A removal tried again records the run no second time.
        fixture.runner.record_job_usage(&claimed).await.unwrap();
    }
}

async fn cost(fixture: &Fixture, job: &QueuedJob) -> Option<u64> {
    let repository = fixture.repository();
    fixture
        .runner
        .job_cost(repository, job)
        .await
        .unwrap()
        .memory()
}

async fn kept_runs(fixture: &Fixture) -> i64 {
    (fixture.runner.store)
        .read(|db| Ok(db.query_row("SELECT count(*) FROM run_usage", [], |row| row.get(0))?))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_job_counts_at_what_its_kept_runs_estimate() {
    let fixture = Fixture::new("").await;
    let rust = queued("ci.yml", "rust");
    assert_eq!(
        (fixture.runner.job_cost(fixture.repository(), &rust))
            .await
            .unwrap(),
        JobCost { estimate: None }
    );

    end_runs(&fixture, 0, &rust, &[9 * GIB, 9 * GIB]).await;
    assert_eq!(cost(&fixture, &rust).await, Some(9 << 30));
    assert_eq!(kept_runs(&fixture).await, 2);
    // Another job of the workflow has a history of its own.
    assert_eq!(cost(&fixture, &queued("ci.yml", "docs")).await, None);
}

#[tokio::test]
async fn a_run_cut_short_leaves_the_cost_and_a_protection_stop_raises_it() {
    let fixture = Fixture::new("").await;
    let rust = queued("ci.yml", "rust");
    end_runs(&fixture, 0, &rust, &[10 * GIB, 10 * GIB]).await;

    let stopped = claimed(&fixture, 2, &rust, 20 * GIB).await;
    fixture
        .runner
        .mark_job_cut_short(&stopped.id, JobStop::Stop)
        .await
        .unwrap();
    fixture.runner.record_job_usage(&stopped).await.unwrap();
    assert_eq!(cost(&fixture, &rust).await, Some(10 << 30));

    let overloaded = claimed(&fixture, 3, &rust, 14 * GIB).await;
    let protection = JobStop::Overload(shoal_protocol::agent_ends::Load::Memory);
    fixture
        .runner
        .mark_job_cut_short(&overloaded.id, protection)
        .await
        .unwrap();
    fixture.runner.record_job_usage(&overloaded).await.unwrap();
    let raised = cost(&fixture, &rust).await;
    assert!(raised > Some(14 << 30), "{raised:?}");
}

/// A claim at second 100 of a job whose workspace reached `peak` bytes,
/// launched at `launched`.
fn claim(peak: Option<u64>, launched: Option<i64>) -> Claim {
    let job = ClaimedJob {
        id: "job".into(),
        repository_id: "repo".into(),
        workspace_id: "ci".into(),
        execution_id: None,
        launched_at: launched.map(UnixTime::from_seconds),
        job: queued("ci.yml", "rust"),
        runner_id: None,
        taken: true,
    };
    let mut claim = Claim::new(job, UnixTime::from_seconds(100));
    claim.peak_memory = peak;
    claim
}

#[test]
fn a_launched_run_lasts_from_its_launch_with_what_its_claim_saw() {
    let mut launched = claim(Some(5), Some(130));
    launched.stop = Some(RunStop::Protection);
    launched.oom_killed = true;
    let run = ended_run(&launched, UnixTime::from_seconds(190), Some(7)).unwrap();
    assert_eq!(run.duration, std::time::Duration::from_secs(60));
    assert_eq!(run.peak_memory, 5);
    assert!(!run.whole);
    assert!(run.oom_killed);
    assert_eq!(
        (run.estimate, run.stop),
        (Some(7), Some(RunStop::Protection))
    );
}

#[test]
fn a_run_never_launched_lasts_from_its_claim() {
    let run = ended_run(&claim(Some(5), None), UnixTime::from_seconds(190), None).unwrap();
    assert_eq!(run.duration, std::time::Duration::from_secs(90));
    assert!(run.whole);
}

#[test]
fn a_run_no_sample_saw_or_one_kept_already_keeps_nothing() {
    let now = UnixTime::from_seconds(190);
    assert!(ended_run(&claim(None, Some(130)), now, None).is_none());
    let mut kept = claim(Some(5), Some(130));
    kept.usage_recorded = true;
    assert!(ended_run(&kept, now, None).is_none());
}
