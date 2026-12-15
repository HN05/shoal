use super::*;
use crate::stand_in::Fixture;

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
        handle: "h".into(),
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
