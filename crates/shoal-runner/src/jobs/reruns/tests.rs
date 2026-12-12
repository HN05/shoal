use super::*;
use crate::stand_in::Fixture;

/// Record the job `id` of a run to rerun, cut off by `cut_off_by`, none
/// for a stop of load protection's.
async fn record(fixture: &Fixture, id: u64, cut_off_by: Option<&str>) {
    let job = StoppedJob {
        run: "https://forge.example/team/repo/actions/runs/7"
            .parse()
            .unwrap(),
        id: JobId::new(id),
        name: format!("job {id}"),
        repository_id: "repo".into(),
        stopped_at: UnixTime::now(),
        cut_off_by: cut_off_by.map(str::to_owned),
    };
    (fixture.runner.store)
        .write(move |tx| records::keep(tx, &job))
        .await
        .unwrap();
}

/// The names of the jobs waiting to rerun here.
async fn waiting(fixture: &Fixture) -> Vec<String> {
    let stopped = fixture.runner.stopped_jobs().await.unwrap();
    let mut names: Vec<_> = stopped.into_iter().map(|job| job.name).collect();
    names.sort();
    names
}

#[tokio::test]
async fn the_hub_takes_the_jobs_cut_off_and_this_machine_forgets_them() {
    let fixture = Fixture::new("").await;
    record(&fixture, 1, Some("the machine going to sleep")).await;
    record(&fixture, 2, None).await;
    *fixture.recorded.handed.lock().unwrap() = Some(Vec::new());
    (fixture.runner.hand_over_cut_off_jobs(&*fixture.daemon))
        .await
        .unwrap();
    let handed = fixture.recorded.handed.lock().unwrap().clone().unwrap();
    let handed: Vec<_> = handed.into_iter().map(|job| job.name).collect();
    assert_eq!(handed, ["job 1"]);
    assert_eq!(waiting(&fixture).await, ["job 2"]);
}

#[tokio::test]
async fn a_machine_in_no_hub_keeps_the_jobs_cut_off() {
    let fixture = Fixture::new("").await;
    record(&fixture, 1, Some("the machine going to sleep")).await;
    (fixture.runner.hand_over_cut_off_jobs(&*fixture.daemon))
        .await
        .unwrap();
    assert_eq!(waiting(&fixture).await, ["job 1"]);
}

#[tokio::test]
async fn a_hand_over_waits_for_the_reruns_another_claims() {
    let fixture = Fixture::new("").await;
    record(&fixture, 1, Some("the machine going to sleep")).await;
    *fixture.recorded.handed.lock().unwrap() = Some(Vec::new());
    let claims = &fixture.runner.claims;
    let rerunning = claims
        .take(Wanted::sole(ClaimKind::JobReruns))
        .await
        .unwrap();

    let handing = fixture.runner.hand_over_cut_off_jobs(&*fixture.daemon);
    tokio::pin!(handing);
    tokio::select! {
        _ = &mut handing => panic!("handed jobs over while reruns were claimed"),
        () = claims.refused.notified() => {}
    }
    assert_eq!(waiting(&fixture).await, ["job 1"]);
    rerunning.release().await.unwrap();
    handing.await.unwrap();

    assert!(waiting(&fixture).await.is_empty());
}

/// A claimed job of run 7 that carries `lower_bound` and whose claim no
/// sample saw run.
fn claimed(lower_bound: Option<u64>) -> ClaimedJob {
    let mut job: shoal_protocol::model::QueuedJob = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h", "id": 3, "run": 7, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/7", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    job.lower_bound = lower_bound;
    ClaimedJob {
        id: "job".into(),
        repository_id: "repo".into(),
        workspace_id: "ci".into(),
        execution_id: None,
        launched_at: None,
        job,
        runner_id: None,
        taken: true,
    }
}

fn taken() -> TakenJob {
    TakenJob {
        run: "https://forge.example/team/repo/actions/runs/7"
            .parse()
            .unwrap(),
        run_id: RunId::new(7),
        id: JobId::new(3),
        name: "rust".to_owned(),
    }
}

#[tokio::test]
async fn a_protection_stop_tells_the_hub_the_bound_its_job_carries() {
    let fixture = Fixture::new("").await;

    (fixture.runner)
        .tell_lower_bound(&*fixture.daemon, &claimed(Some(12 << 30)), &taken())
        .await;

    let told = fixture.recorded.bounds.lock().unwrap().clone();
    let expected = JobLowerBound {
        run: taken().run,
        name: "rust".to_owned(),
        bytes: 12 << 30,
    };
    assert_eq!(told, [expected]);
}

#[tokio::test]
async fn a_stop_that_bounds_its_job_by_nothing_tells_the_hub_nothing() {
    let fixture = Fixture::new("").await;

    (fixture.runner)
        .tell_lower_bound(&*fixture.daemon, &claimed(None), &taken())
        .await;

    assert!(fixture.recorded.bounds.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_stop_of_another_job_than_the_claimed_one_tells_the_hub_nothing() {
    let fixture = Fixture::new("").await;
    let other = TakenJob {
        name: "docs".to_owned(),
        ..taken()
    };

    (fixture.runner)
        .tell_lower_bound(&*fixture.daemon, &claimed(Some(12 << 30)), &other)
        .await;

    assert!(fixture.recorded.bounds.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_stop_of_a_job_of_another_run_tells_the_hub_nothing() {
    let fixture = Fixture::new("").await;
    let other = TakenJob {
        run: "https://forge.example/team/repo/actions/runs/8"
            .parse()
            .unwrap(),
        run_id: RunId::new(8),
        ..taken()
    };
    // As a claim that could not read the run its runner took records it.
    let mut unread = claimed(Some(12 << 30));
    unread.job.run.url = other.run.clone();

    (fixture.runner)
        .tell_lower_bound(&*fixture.daemon, &unread, &other)
        .await;

    assert!(fixture.recorded.bounds.lock().unwrap().is_empty());
}
