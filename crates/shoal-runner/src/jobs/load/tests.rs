use std::time::Duration;

use serde_json::json;
use shoal_ids::execution_ids::ExecutionId;

use super::*;
use crate::stand_in::{self, Fixture};

fn queued() -> QueuedJob {
    serde_json::from_value(json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap()
}

fn record_execution(fixture: &Fixture, execution: &ExecutionId, workspace: &SpaceId) {
    let mut executions = fixture.recorded.executions.lock().unwrap();
    executions.ids.insert(execution.clone());
    executions.spaces.insert(workspace.clone());
}

async fn ages(fixture: &Fixture) -> Vec<Duration> {
    let loads = fixture.runner.job_loads(&*fixture.daemon()).await.unwrap();
    loads.into_iter().map(|load| load.age).collect()
}

#[tokio::test]
async fn a_job_counts_as_just_started_until_its_runner_starts() {
    let fixture = Fixture::supplying("", stand_in::unsampled).await;
    let admitted = ("admitted".into(), fixture.repository().clone(), queued());
    fixture.recorded.admitted.lock().unwrap().push(admitted);
    assert_eq!(ages(&fixture).await, [Duration::ZERO]);
    fixture.recorded.admitted.lock().unwrap().clear();

    // Its age counts from its runner's start, however long ago it was admitted.
    let execution = ExecutionId::generate();
    let ten_minutes_ago = UnixTime::now() - Duration::from_secs(600);
    let job = queued();
    let claim = fixture
        .record_claim(
            "launched",
            &job,
            Some(ten_minutes_ago),
            Some(execution.clone()),
        )
        .await;
    record_execution(&fixture, &execution, &claim.space_id);
    assert!(ages(&fixture).await[0] >= Duration::from_secs(600));

    // One whose runner has not started yet has just started.
    let starting = fixture.record_claim("starting", &job, None, None).await;
    let _claiming = fixture.runner.begin_claim(&starting.id).await.unwrap();
    assert_eq!(ages(&fixture).await.len(), 2);
    let found = ages(&fixture).await;
    assert!(found.contains(&Duration::ZERO), "{found:?}");
}

#[tokio::test]
async fn a_job_whose_runner_ended_reserves_nothing_while_its_workspace_remains() {
    let fixture = Fixture::supplying("", stand_in::unsampled).await;
    let execution = ExecutionId::generate();
    let job = queued();
    fixture
        .record_claim("ended", &job, Some(UnixTime::now()), Some(execution))
        .await;
    assert!(ages(&fixture).await.is_empty());

    // A claim whose runner is not recorded counts only while it runs.
    let unrecorded = fixture.record_claim("unrecorded", &job, None, None).await;
    assert!(ages(&fixture).await.is_empty());
    let claiming = fixture.runner.begin_claim(&unrecorded.id).await.unwrap();
    assert!(claiming.is_some());
    assert_eq!(ages(&fixture).await.len(), 1);
    drop(claiming);
    // Or once its workspace runs an execution the next pass adopts.
    record_execution(&fixture, &ExecutionId::generate(), &unrecorded.space_id);
    assert_eq!(ages(&fixture).await.len(), 1);
}

#[test]
fn a_job_in_a_scope_holds_its_working_set_and_its_containers() {
    assert_eq!(held_memory(Some(100), Some(900), Some(800)), Some(900));
    assert_eq!(held_memory(Some(100), Some(900), None), Some(100));
    // Without a scope, the sample counts the processes and containers both.
    assert_eq!(held_memory(None, Some(900), Some(800)), Some(900));
}

#[test]
fn what_a_container_job_s_end_frees_no_ram_of_counts_its_containers_swap_and_cache() {
    // An 8 GiB container with 4 GiB swapped frees only 4 GiB of RAM.
    assert_eq!(outlasting(Some(1 << 30), Some(4 << 30)), Some(5 << 30));
    assert_eq!(outlasting(Some(1 << 30), None), Some(1 << 30));
    // Where no slice reads the job's scopes, nothing is known.
    assert_eq!(outlasting(None, Some(4 << 30)), None);
}

/// The stop order ranks no running job, so its load carries the band its
/// claim kept from admission, for its jobs' grants.
#[tokio::test]
async fn a_claimed_job_loads_with_the_band_admission_let_it_start_in() {
    use shoal_protocol::{
        priority::Priority,
        rank::{Band, Tier},
    };
    let fixture = Fixture::supplying("", stand_in::unsampled).await;
    let execution = ExecutionId::generate();
    let claim = fixture
        .record_claim(
            "ranked",
            &queued(),
            Some(UnixTime::now()),
            Some(execution.clone()),
        )
        .await;
    record_execution(&fixture, &execution, &claim.space_id);
    let band = Band::Ranked {
        priority: Priority::NORMAL,
        tier: Tier::Checking,
    };
    let id = claim.id.clone();
    (fixture.runner.store)
        .write(move |tx| {
            crate::jobs::claimed::records::amend(tx, &id, |claim| claim.band = Some(band))
        })
        .await
        .unwrap();

    let loads = fixture.runner.job_loads(&*fixture.daemon()).await.unwrap();

    let bands: Vec<_> = loads.iter().map(|load| load.band).collect();
    assert_eq!(bands, [Some(band)]);
}

const GIB: u64 = 1 << 30;

/// A build that peaks at 8 GiB while it compiles, then runs its tests at
/// 1 GiB, through its first `steps`, its step 8 peaking at `late_peak`.
fn build(steps: usize, late_peak: u64) -> Curve {
    let mut recording = shoal_curves::Recording::new(shoal_curves::READ_STEP);
    let build = [1, 2, 8, 8, 8, 1, 1, 1, late_peak, 1];
    for (step, memory) in build.into_iter().enumerate().take(steps) {
        recording.record(shoal_curves::Reading {
            at: shoal_curves::READ_STEP * u32::try_from(step).unwrap(),
            memory: memory * GIB,
            cpu: None,
            concurrency: None,
            programs: shoal_curves::Programs::new(),
            fifo: shoal_curves::FifoUse::Unknown,
        });
    }
    recording.curve()
}

#[tokio::test]
async fn a_job_keeps_how_far_its_final_samples_used_more_than_its_prediction() {
    let fixture = Fixture::supplying("", stand_in::unsampled).await;
    let earlier = vec![build(10, 1); 3];
    let mut matcher = Matcher::new(&earlier, []).unwrap();
    matcher.follow(&build(8, 3));
    let id: QueueEntryId = "job".into();
    let forecasts = &fixture.runner.jobs.forecasts;
    forecasts.lock().unwrap().insert(id.clone(), Some(matcher));
    assert_eq!(fixture.runner.shortfall(&id, &build(10, 3)), Some(2 * GIB));
}

/// A job that has run for `age` and is estimated to take `seconds`, none
/// while unknown.
fn aged(age: Duration, seconds: Option<u64>) -> JobLoad {
    JobLoad {
        cost: JobCost {
            estimate: Some(estimate(seconds)),
            ..JobCost::default()
        },
        ..unestimated(age)
    }
}

/// A job that has run for `age` without an estimate.
fn unestimated(age: Duration) -> JobLoad {
    JobLoad {
        space: None,
        age,
        cost: JobCost::default(),
        prediction: None,
        memory: None,
        outlasting: None,
        band: None,
    }
}

/// An estimate of 1 GiB that a run takes `seconds`, none while unknown.
fn estimate(seconds: Option<u64>) -> shoal_protocol::runs::Estimate {
    shoal_protocol::runs::Estimate {
        memory: 1 << 30,
        source: shoal_protocol::runs::EstimateSource::Own,
        margin: None,
        duration: seconds.map(|seconds| shoal_protocol::runs::ExpectedDuration {
            seconds,
            margin: 0,
            source: shoal_protocol::runs::EstimateSource::Own,
            errors: shoal_protocol::runs::EstimateSource::Own,
        }),
    }
}

#[test]
fn a_job_ends_once_its_expected_duration_passes_its_age() {
    let minutes = |count: u64| Duration::from_secs(count * 60);
    assert_eq!(
        ends_in(&aged(minutes(10), Some(30 * 60))),
        Some(minutes(20))
    );
    assert_eq!(ends_in(&aged(minutes(40), Some(30 * 60))), None);
    assert_eq!(ends_in(&aged(minutes(10), None)), None);
}

#[test]
fn a_job_counts_at_its_whole_estimate_or_without_one_at_an_agents_start() {
    assert_eq!(counted_at(&aged(Duration::ZERO, None)), CountedAt::Estimate);
    assert_eq!(
        counted_at(&unestimated(Duration::ZERO)),
        CountedAt::AgentStart
    );
}
