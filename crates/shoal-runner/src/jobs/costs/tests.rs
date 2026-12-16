use serde_json::json;
use shoal_daemon_base::jobs::JobCost;
use shoal_protocol::model::WorkspaceUsage;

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

async fn kept_runs(fixture: &Fixture) -> usize {
    shoal_daemon_base::run_usage::kept_runs(&fixture.runner.store.state())
}

#[tokio::test]
async fn a_job_counts_at_what_its_kept_runs_estimate() {
    let fixture = Fixture::new("").await;
    let rust = queued("ci.yml", "rust");
    assert_eq!(
        (fixture.runner.job_cost(fixture.repository(), &rust))
            .await
            .unwrap(),
        JobCost::default()
    );

    end_runs(&fixture, 0, &rust, &[9 * GIB, 9 * GIB]).await;
    assert_eq!(cost(&fixture, &rust).await, Some(9 << 30));
    assert_eq!(kept_runs(&fixture).await, 2);
    // Another job of the workflow has a history of its own.
    assert_eq!(cost(&fixture, &queued("ci.yml", "docs")).await, None);
}

#[tokio::test]
async fn a_run_cut_short_within_the_cost_leaves_it_and_one_past_it_raises_it() {
    let fixture = Fixture::new("").await;
    let rust = queued("ci.yml", "rust");
    end_runs(&fixture, 0, &rust, &[10 * GIB, 10 * GIB]).await;

    let within = claimed(&fixture, 2, &rust, 8 * GIB).await;
    let protection = JobStop::Overload(shoal_protocol::agent_ends::Load::Memory);
    fixture
        .runner
        .mark_job_cut_short(&within.id, protection)
        .await
        .unwrap();
    fixture.runner.record_job_usage(&within).await.unwrap();
    assert_eq!(cost(&fixture, &rust).await, Some(10 << 30));

    let past = claimed(&fixture, 3, &rust, 14 * GIB).await;
    fixture
        .runner
        .mark_job_cut_short(&past.id, JobStop::Stop)
        .await
        .unwrap();
    fixture.runner.record_job_usage(&past).await.unwrap();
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
fn a_run_an_idle_machine_cut_counts_at_the_room_it_had() {
    let mut cut = claim(Some(5), None);
    cut.may_use = Some(6);
    let counted = |claim: &Claim, estimate| {
        let counted = Counted {
            estimate,
            shortfall: None,
        };
        let run = ended_run(claim, UnixTime::from_seconds(190), counted).unwrap();
        run.estimate
    };
    assert_eq!(counted(&cut, Some(9)), Some(6));
    assert_eq!(counted(&cut, Some(4)), Some(4));
    assert_eq!(counted(&claim(Some(5), None), Some(9)), Some(9));
}

#[test]
fn a_launched_run_lasts_from_its_launch_with_what_its_claim_saw() {
    let mut launched = claim(Some(5), Some(130));
    launched.stop = Some(RunStop::Protection);
    launched.oom_killed = true;
    let run = ended_run(
        &launched,
        UnixTime::from_seconds(190),
        Counted {
            estimate: Some(7),
            shortfall: None,
        },
    )
    .unwrap();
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
    let run = ended_run(
        &claim(Some(5), None),
        UnixTime::from_seconds(190),
        Counted::default(),
    )
    .unwrap();
    assert_eq!(run.duration, std::time::Duration::from_secs(90));
    assert!(run.whole);
}

#[test]
fn a_run_no_sample_saw_or_one_kept_already_keeps_nothing() {
    let now = UnixTime::from_seconds(190);
    assert!(ended_run(&claim(None, Some(130)), now, Counted::default()).is_none());
    let mut kept = claim(Some(5), Some(130));
    kept.usage_recorded = true;
    assert!(ended_run(&kept, now, Counted::default()).is_none());
}

/// A sample, read `seconds` after the epoch, of a workspace holding
/// `memory` bytes, using `cpu_percent` and running `program` in each
/// process.
fn sample(seconds: i64, memory: u64, cpu_percent: Option<f64>, program: &str) -> WorkspaceSample {
    let usage = WorkspaceUsage {
        cpu_percent,
        memory_bytes: memory,
        command_memory_bytes: 0,
        processes: 2,
    };
    WorkspaceSample {
        usage,
        programs: [(program.to_owned(), 2)].into(),
        sampled_at: UnixTime::from_seconds(seconds),
    }
}

#[test]
fn a_sample_raises_the_peak_and_joins_the_curve_from_the_claim() {
    let mut sampled = claim(None, Some(130));
    add_sample(&mut sampled, sample(105, 30, None, "cargo"), None);
    let held = Tokens {
        granted: 2,
        circulating: 2,
        idle: 0,
    };
    add_sample(
        &mut sampled,
        sample(125, 10, Some(150.0), "rustc"),
        Some(held),
    );
    assert_eq!(sampled.peak_memory, Some(30));
    let run = ended_run(&sampled, UnixTime::from_seconds(190), Counted::default()).unwrap();
    let steps: Vec<_> = (run.curve.steps().iter())
        .map(|step| step.as_ref().map(|step| (step.memory, step.millicores)))
        .collect();
    // The second sample's CPU counts over the 20 seconds since the first.
    assert_eq!(steps, [Some((30, None)), None, Some((10, Some(1500)))]);
    let last = run.curve.steps()[2].as_ref().unwrap();
    assert_eq!(last.programs, [("rustc".to_owned(), 2)].into());
    // Its jobserver ran three jobs as the second sample was read, on tokens
    // its clients took.
    assert_eq!((last.concurrency, last.fifo), (Some(3), FifoUse::Read));
}

#[test]
fn a_sample_the_claim_took_before_adds_nothing() {
    let mut sampled = claim(None, Some(130));
    add_sample(&mut sampled, sample(105, 30, Some(100.0), "cargo"), None);
    let once = (sampled.peak_memory, sampled.curve.clone());
    add_sample(&mut sampled, sample(105, 30, Some(100.0), "cargo"), None);
    add_sample(&mut sampled, sample(95, 90, Some(100.0), "cargo"), None);
    assert_eq!((sampled.peak_memory, sampled.curve), once);
}

#[tokio::test]
async fn a_stop_past_its_jobs_cost_bounds_the_job_at_its_peak() {
    let fixture = Fixture::new("").await;
    let rust = queued("ci.yml", "rust");
    end_runs(&fixture, 0, &rust, &[8 * GIB, 8 * GIB, 8 * GIB]).await;

    let stopping = claimed(&fixture, 3, &rust, 12 * GIB).await;
    let bound = fixture.runner.lower_bound_at_stop(&stopping).await.unwrap();

    assert_eq!(bound, Some(12 << 30));
}

#[tokio::test]
async fn a_job_counts_at_least_at_the_bound_it_carries() {
    let fixture = Fixture::new("").await;
    let rust = queued("ci.yml", "rust");
    end_runs(&fixture, 0, &rust, &[8 * GIB, 8 * GIB, 8 * GIB]).await;
    let bounded = QueuedJob {
        lower_bound: Some(12 << 30),
        ..rust.clone()
    };

    let raised = cost(&fixture, &bounded).await;

    assert!(raised > Some(12 << 30), "{raised:?}");
    assert_eq!(cost(&fixture, &rust).await, Some(8 << 30));
}

#[tokio::test]
async fn a_job_with_an_estimate_that_reaches_shoal_counts_its_jobs() {
    let fixture = Fixture::new("").await;
    let rust = queued("ci.yml", "rust");
    let unknown = fixture.runner.job_cost(fixture.repository(), &rust).await;
    assert_eq!(unknown.unwrap().jobs, None, "nothing says what a job costs");
    end_runs(&fixture, 0, &rust, &[8 * GIB, 8 * GIB, 8 * GIB]).await;
    let cost = fixture.runner.job_cost(fixture.repository(), &rust).await;
    assert!(cost.unwrap().jobs.is_some());
}
