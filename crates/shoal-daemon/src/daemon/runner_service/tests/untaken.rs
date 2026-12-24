//! Claimed jobs whose runner never takes them.
use super::*;
use crate::protocol::{self, Control, ExecutionEvent};

/// Claim job 11 of run 3, whose runner peaked at 6 MB, returning its
/// workspace.
async fn claimed(fixture: &Fixture) -> SpaceId {
    let manager = &fixture.manager;
    admit_and_claim(manager).await;
    let workspace = manager.runner.claimed_jobs().await.unwrap()[0]
        .space_id
        .clone();
    sample_peaks(manager).await;
    workspace
}

/// Have the forge list job 11 no longer as waiting, and name the runner
/// with `uuid` in the log of the task it runs as.
fn taken_by(fixture: &Fixture, uuid: &str) {
    fixture.waiting.lock().unwrap().clear();
    let job = json!({"id": 11, "handle": "h11", "status": "running", "task_id": 40});
    let log = format!(
        "2026-11-24T12:00:00.0000000Z Runner {uuid} (version:v13.2.1) received task 40 of job rust, triggered by event: push\n"
    );
    let mut answers = fixture.answers.lock().unwrap();
    answers.insert(
        "GET /api/v1/repos/team/repo/actions/jobs/11".into(),
        job.to_string(),
    );
    answers.insert(
        "GET /api/v1/repos/team/repo/actions/jobs/11/logs?step=0".into(),
        log,
    );
}

#[tokio::test]
async fn a_runner_whose_job_another_runner_took_is_stopped_and_counts_no_run() {
    let fixture = fixture(vec![job("h11", 11, 3)], "").await;
    let manager = &fixture.manager;
    let workspace = claimed(&fixture).await;
    let ConnectedRunner {
        mut connection,
        executing,
    } = connect_runner(manager, &workspace, false).await;
    taken_by(&fixture, "other-uuid");

    let polling = tokio::spawn({
        let manager = manager.clone();
        async move { manager.runner.refresh_waiting_jobs(&*manager).await }
    });
    let control: Control = read(&mut connection).await;
    assert!(matches!(&control, Control::Stop { .. }), "{control:?}");
    let event = ExecutionEvent::Finished {
        exit_code: 143,
        error: None,
        memory: None,
    };
    protocol::write(connection.get_mut(), &event).await.unwrap();
    let control: Control = read(&mut connection).await;
    assert!(matches!(control, Control::Finished { .. }), "{control:?}");
    executing.await.unwrap().unwrap();
    polling.await.unwrap().unwrap();
    assert_eq!(logged_stops(manager), [JobStop::Untaken]);

    finish_ended_jobs(manager).await;
    assert!(manager.runner.claimed_jobs().await.unwrap().is_empty());
    assert!(manager.spaces.workspace_by_id(&workspace).await.is_err());
    assert_eq!(usage_runs(manager).await, 0);
    // The job runs on the other runner, which a cancel would end.
    assert!(!cancelled(&fixture, 3) && !cancelled_alone(&fixture));
}

#[tokio::test]
async fn a_runner_that_took_its_job_runs_on_and_its_taker_is_read_once() {
    let fixture = fixture(vec![job("h11", 11, 3)], "").await;
    let manager = &fixture.manager;
    claimed(&fixture).await;
    taken_by(&fixture, "runner-uuid");

    refresh_waiting_jobs(manager).await;
    refresh_waiting_jobs(manager).await;

    assert!(logged_stops(manager).is_empty());
    assert_eq!(manager.runner.claimed_jobs().await.unwrap().len(), 1);
    let reads = (fixture.server.received().iter())
        .filter(|request| request.line == "GET /api/v1/repos/team/repo/actions/jobs/11")
        .count();
    assert_eq!(reads, 1);
}

#[tokio::test]
async fn a_runner_that_exits_without_its_job_counts_no_run() {
    let fixture = fixture(vec![job("h11", 11, 3)], "").await;
    let manager = &fixture.manager;
    let workspace = claimed(&fixture).await;
    // It found its job taken already and exited before a poll saw it go.
    taken_by(&fixture, "other-uuid");
    runner_exits(manager, &workspace).await;

    finish_ended_jobs(manager).await;
    assert!(manager.runner.claimed_jobs().await.unwrap().is_empty());
    assert_eq!(usage_runs(manager).await, 0);
}

#[tokio::test]
async fn a_runner_that_ran_its_job_counts_its_run_though_no_poll_saw_it_take_it() {
    let fixture = fixture(vec![job("h11", 11, 3)], "").await;
    let manager = &fixture.manager;
    let workspace = claimed(&fixture).await;
    taken_by(&fixture, "runner-uuid");
    runner_exits(manager, &workspace).await;

    finish_ended_jobs(manager).await;
    assert!(manager.runner.claimed_jobs().await.unwrap().is_empty());
    assert_eq!(usage_runs(manager).await, 1);
}

/// Load-stop the claim of job 11, which the forge lists as `listed` with
/// `log` as its first step's log.
async fn load_stop(fixture: &Fixture, listed: Value, log: &str) {
    let manager = &fixture.manager;
    let workspace = claimed(fixture).await;
    let ConnectedRunner {
        mut connection,
        executing,
    } = connect_runner(manager, &workspace, false).await;
    {
        let mut answers = fixture.answers.lock().unwrap();
        let job = "GET /api/v1/repos/team/repo/actions/jobs/11";
        answers.insert(job.into(), listed.to_string());
        answers.insert(format!("{job}/logs?step=0"), log.into());
    }

    let stopping = tokio::spawn({
        let (manager, workspace) = (manager.clone(), workspace.clone());
        async move {
            let memory = crate::daemon::overload::Pressure::Memory(
                shoal_protocol::test_support::pressure::IN_USE,
            );
            let stop = JobStop::Overload(memory.load());
            manager
                .runner
                .stop_job_to_rerun(&*manager, &workspace, stop)
                .await
        }
    });
    let control: Control = read(&mut connection).await;
    assert!(matches!(&control, Control::Stop { .. }), "{control:?}");
    let event = ExecutionEvent::Finished {
        exit_code: 143,
        error: None,
        memory: None,
    };
    protocol::write(connection.get_mut(), &event).await.unwrap();
    let control: Control = read(&mut connection).await;
    assert!(matches!(control, Control::Finished { .. }), "{control:?}");
    executing.await.unwrap().unwrap();
    assert!(stopping.await.unwrap().unwrap());
    assert!(shoal_runner::test_support::stopped_jobs(&manager.store.state()).is_empty());
}

/// A load stop of a claim whose runner took no job cut nothing off: the job
/// still waits for any runner, so the stop records no retry that a cancel of
/// its run would set off, and cancels nothing.
#[tokio::test]
async fn a_load_stop_before_its_runner_took_the_job_records_no_retry() {
    let fixture = fixture(vec![job("h11", 11, 3)], "").await;
    let waiting = json!({"id": 11, "handle": "h11", "status": "waiting", "task_id": 0});
    load_stop(&fixture, waiting, "").await;
    assert!(!cancelled(&fixture, 3) && !cancelled_alone(&fixture));
    let alerts = alerts(&fixture.manager, AlertKind::RunnerFailed).await;
    assert!(alerts.is_empty(), "{alerts:?}");
}

/// A runner holds the job's task, but the forge names none yet, which may be
/// this machine's runner just after it took the job: the stop guesses
/// nothing and tells the user it reran nothing.
#[tokio::test]
async fn a_load_stop_of_a_task_the_forge_names_no_runner_of_tells_of_no_retry() {
    let fixture = fixture(vec![job("h11", 11, 3)], "").await;
    let running = json!({"id": 11, "handle": "h11", "status": "running", "task_id": 40});
    load_stop(&fixture, running, "").await;
    let alerts = alerts(&fixture.manager, AlertKind::RunnerFailed).await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(alerts[0].contains("names no runner"), "{alerts:?}");
}
