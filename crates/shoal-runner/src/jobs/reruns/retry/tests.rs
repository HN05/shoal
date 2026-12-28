use super::*;
use crate::stand_in::Fixture;
use shoal_core::test_support::stalls::guard;
use shoal_forge_types::numbers::JobId;

async fn record(fixture: &Fixture, id: u64, cut_off_by: Option<&str>) {
    let job = StoppedJob {
        run: "https://forge.example/team/repo/actions/runs/7"
            .parse()
            .unwrap(),
        id: JobId::new(id),
        handle: Some("first".into()),
        name: format!("job {id}"),
        repository_id: "repo".into(),
        stopped_at: UnixTime::now(),
        cut_off_by: cut_off_by.map(str::to_owned),
        source: None,
    };
    (fixture.runner.store)
        .write(move |tx| records::keep(tx, &job))
        .await
        .unwrap();
}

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
    assert_eq!(handed[0].handle.as_deref(), Some("first"));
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
        () = guard("a refused claim", claims.refused.notified()) => {}
    }
    assert_eq!(waiting(&fixture).await, ["job 1"]);
    rerunning.release().await.unwrap();
    handing.await.unwrap();

    assert!(waiting(&fixture).await.is_empty());
}

#[tokio::test]
async fn settling_an_earlier_attempt_keeps_a_new_stop_of_the_same_job() {
    let fixture = Fixture::new("").await;
    let runner = &fixture.runner;
    record(&fixture, 1, None).await;
    let first = runner.stopped_jobs().await.unwrap().pop().unwrap();
    let mut next = runner.stopped_jobs().await.unwrap().pop().unwrap();
    next.handle = Some("second".into());
    runner
        .store
        .write(move |tx| records::keep(tx, &next))
        .await
        .unwrap();
    runner.forget_job_rerun(first).await.unwrap();
    let pending = runner.stopped_jobs().await.unwrap();
    assert_eq!(pending[0].handle.as_deref(), Some("second"));
}

#[tokio::test]
async fn a_temporary_refusal_or_pending_cancellation_keeps_the_retry() {
    let fixture = Fixture::new("").await;
    let runner = &fixture.runner;
    record(&fixture, 1, None).await;
    let job = runner.stopped_jobs().await.unwrap().pop().unwrap();
    let refused = Err(anyhow::anyhow!("retry temporarily refused"));
    assert!(!runner.rerun_settled(&*fixture.daemon, &job, refused).await);
    assert!(
        !runner
            .rerun_settled(&*fixture.daemon, &job, Ok(JobRerun::Unfinished))
            .await
    );
}
