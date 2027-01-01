use super::{
    GitHubState, admit_and_claim, finish_ended_jobs, github_fixture, github_job, launched,
    sample_peaks, usage_runs,
};
use crate::{
    daemon::{Manager, executions::ExecutionKind},
    forge::numbers::RunnerId,
};

async fn launched_ago(manager: &Manager, id: &str, seconds: u64) {
    let at = crate::time::UnixTime::now() - std::time::Duration::from_secs(seconds);
    let id = id.into();
    manager
        .store
        .write(move |tx| {
            shoal_runner::test_support::amend_claim(tx, &id, |claim| {
                claim.job.launched_at = Some(at);
            })
        })
        .await
        .unwrap();
}

fn deleted(state: &std::sync::Mutex<GitHubState>) -> Vec<String> {
    state.lock().unwrap().deleted.clone()
}

#[tokio::test]
async fn a_jobs_runner_runs_from_its_copy_and_goes_once_no_job_is_left_for_it() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    fixture.state.lock().unwrap().queued = vec![github_job(11, 1)];
    admit_and_claim(manager).await;
    let claimed = manager.runner.claimed_jobs().await.unwrap();
    let [job] = &claimed[..] else {
        panic!("{claimed:?}");
    };
    assert_eq!(job.runner_id, Some(RunnerId::new(77)));
    let workspace = manager.spaces.workspace_by_id(&job.space_id).await.unwrap();
    assert_eq!(workspace.at().unwrap().commit, fixture.head);
    let (command, started) = launched(workspace.id.as_str());
    let copy = manager.runner.job_directory(&job.id).join("runner");
    assert_eq!(command.argv, [copy.join("run.sh").into_os_string()]);
    assert!(copy.join("run.sh").exists() && copy.join("bin/Runner.Listener").exists());
    assert_eq!(
        std::fs::read_link(copy.join("_work/repo/repo")).unwrap(),
        workspace.path
    );

    manager.runner.release_idle_runners().await.unwrap();
    launched_ago(manager, job.id.as_str(), 120).await;
    fixture.state.lock().unwrap().busy = Some(true);
    manager.runner.release_idle_runners().await.unwrap();
    fixture.state.lock().unwrap().busy = Some(false);
    manager.runner.release_idle_runners().await.unwrap();
    assert!(deleted(&fixture.state).is_empty());
    fixture.state.lock().unwrap().labels = vec!["shoal-old"];
    manager.runner.release_idle_runners().await.unwrap();
    assert_eq!(deleted(&fixture.state), ["77"]);

    sample_peaks(manager).await;
    manager
        .agents
        .finish_execution(
            &**manager,
            started.plan.id.clone(),
            ExecutionKind::Command,
            Some(0),
        )
        .await
        .unwrap();
    finish_ended_jobs(manager).await;
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_err());
    assert_eq!(deleted(&fixture.state), ["77", "77"]);
    assert_eq!(usage_runs(manager).await, 0);
}

#[tokio::test]
async fn a_runner_that_took_a_job_stays_until_the_job_ends() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    fixture.state.lock().unwrap().queued = vec![github_job(11, 1)];
    admit_and_claim(manager).await;
    let job = manager.runner.claimed_jobs().await.unwrap().remove(0);
    let (_, started) = launched(job.space_id.as_str());
    launched_ago(manager, job.id.as_str(), 120).await;
    let directory = manager.runner.job_directory(&job.id);
    std::fs::write(directory.join("took-run"), "1\n").unwrap();
    fixture.state.lock().unwrap().queued.clear();
    manager.runner.release_idle_runners().await.unwrap();
    assert!(deleted(&fixture.state).is_empty());

    sample_peaks(manager).await;
    manager
        .agents
        .finish_execution(
            &**manager,
            started.plan.id.clone(),
            ExecutionKind::Command,
            Some(0),
        )
        .await
        .unwrap();
    finish_ended_jobs(manager).await;
    assert_eq!(deleted(&fixture.state), ["77"]);
    assert_eq!(usage_runs(manager).await, 1);
}
