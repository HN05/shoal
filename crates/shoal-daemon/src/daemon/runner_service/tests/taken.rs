//! The job a runner registered for one job took, as the daemon follows it.
use serde_json::json;

use super::*;
use crate::daemon::runner_service::JobStop;
use crate::daemon::{
    runner_service::tests::{admit_and_claim, github_fixture, github_job, launched},
    test_support::git,
};
use crate::forge::numbers::{JobId, RunId};
use shoal_forge::ci::runner::RunnerRequests;
use shoal_protocol::space_names::SpaceSelector;
use shoal_runner::jobs::ClaimedJob;

/// Claim GitHub's job 11 of run 1 and report, as its runner's hook does,
/// that the runner took a job of `run`, returning the claim and the job's
/// directory.
async fn report(manager: &Manager, run: u64) -> (ClaimedJob, std::path::PathBuf) {
    admit_and_claim(manager).await;
    let job = manager.runner.claimed_jobs().await.unwrap().remove(0);
    launched(job.workspace_id.as_str());
    let directory = manager.runner.job_directory(&job.id);
    // The hook holds a job of another run than the claimed one back.
    if run != 1 {
        std::fs::write(directory.join("awaits"), "").unwrap();
    }
    std::fs::write(directory.join("took-run"), format!("{run}\n")).unwrap();
    (job, directory)
}

fn taken(id: u64, run: u64, name: &str) -> serde_json::Value {
    json!({"id": id, "run_id": run, "name": name, "status": "in_progress", "labels": ["shoal"], "runner_id": 77})
}

#[tokio::test]
async fn a_job_of_the_claimed_run_goes_on_and_its_claim_names_it() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    {
        let mut state = fixture.state.lock().unwrap();
        state.queued = vec![github_job(11, 1)];
        state.taken.insert(1, taken(12, 1, "docs"));
    }
    let (job, directory) = report(manager, 1).await;
    manager.runner.follow_taken_jobs(&**manager).await.unwrap();
    assert!(directory.join("prepared").exists());
    let claimed = manager.runner.claimed_jobs().await.unwrap().remove(0);
    assert_eq!(
        (claimed.job.job.id, claimed.job.job.name.as_str()),
        (JobId::new(12), "docs")
    );
    let workspace = manager
        .spaces
        .workspace_by_id(&job.workspace_id)
        .await
        .unwrap();
    assert_eq!(
        git(&workspace.path, &["rev-parse", "HEAD"]).trim(),
        fixture.head
    );
}

#[tokio::test]
async fn a_job_of_another_run_waits_until_its_workspace_is_at_that_runs_commit() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    {
        let mut state = fixture.state.lock().unwrap();
        state.queued = vec![github_job(11, 1)];
        state.taken.insert(2, taken(21, 2, "rust"));
    }
    let (job, directory) = report(manager, 2).await;
    manager.runner.follow_taken_jobs(&**manager).await.unwrap();
    assert!(directory.join("prepared").exists());
    let workspace = manager
        .spaces
        .workspace_by_id(&job.workspace_id)
        .await
        .unwrap();
    assert_eq!(
        git(&workspace.path, &["rev-parse", "HEAD"]).trim(),
        fixture.topic
    );
    assert_eq!(workspace.at().unwrap().commit, fixture.topic);
    let claimed = manager.runner.claimed_jobs().await.unwrap().remove(0);
    assert_eq!(
        (claimed.job.job.id, claimed.job.job.run),
        (JobId::new(21), RunId::new(2))
    );
    assert!(claimed.job.run.url.url().ends_with("/actions/runs/2"));
}

#[tokio::test]
async fn a_workspace_that_cannot_move_fails_the_job() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    fixture.state.lock().unwrap().queued = vec![github_job(11, 1)];
    let (job, directory) = report(manager, 3).await;
    manager.runner.follow_taken_jobs(&**manager).await.unwrap();
    assert!(directory.join("refused").exists());
    // Run 3 cannot be read, and stopping the job still cancels it.
    let claimed = manager.runner.claimed_jobs().await.unwrap().remove(0);
    assert!(claimed.job.run.url.url().ends_with("/actions/runs/3"));
    let workspace = manager
        .spaces
        .workspace_by_id(&job.workspace_id)
        .await
        .unwrap();
    assert_eq!(
        git(&workspace.path, &["rev-parse", "HEAD"]).trim(),
        fixture.head
    );
}

#[tokio::test]
async fn a_job_of_the_claimed_run_keeps_the_checkout_its_steps_made() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    fixture.state.lock().unwrap().queued = vec![github_job(11, 1)];
    let (job, directory) = report(manager, 1).await;
    let workspace = manager
        .spaces
        .workspace_by_id(&job.workspace_id)
        .await
        .unwrap();
    git(
        &workspace.path,
        &["checkout", "-q", "--detach", &fixture.topic],
    );
    manager.runner.follow_taken_jobs(&**manager).await.unwrap();
    assert!(directory.join("prepared").exists());
    assert_eq!(
        git(&workspace.path, &["rev-parse", "HEAD"]).trim(),
        fixture.topic
    );
}

#[tokio::test]
async fn a_job_whose_commit_cannot_be_fetched_still_names_its_run() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    fixture.state.lock().unwrap().queued = vec![github_job(11, 1)];
    let (job, directory) = report(manager, 4).await;
    manager.runner.follow_taken_jobs(&**manager).await.unwrap();
    assert!(directory.join("refused").exists());
    // Stopping the job cancels the run it took, not the claimed one.
    let claimed = manager.runner.claimed_jobs().await.unwrap().remove(0);
    assert!(claimed.job.run.url.url().ends_with("/actions/runs/4"));
    let workspace = manager
        .spaces
        .workspace_by_id(&job.workspace_id)
        .await
        .unwrap();
    assert_eq!(
        git(&workspace.path, &["rev-parse", "HEAD"]).trim(),
        fixture.head
    );
}

#[tokio::test]
async fn a_job_whose_name_cannot_be_read_still_runs_at_its_runs_commit() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    fixture.state.lock().unwrap().queued = vec![github_job(11, 1)];
    let (job, directory) = report(manager, 5).await;
    manager.runner.follow_taken_jobs(&**manager).await.unwrap();
    assert!(directory.join("prepared").exists());
    let claimed = manager.runner.claimed_jobs().await.unwrap().remove(0);
    assert!(claimed.job.run.url.url().ends_with("/actions/runs/5"));
    assert_eq!(claimed.job.job.id, JobId::new(11));
    let workspace = manager
        .spaces
        .workspace_by_id(&job.workspace_id)
        .await
        .unwrap();
    assert_eq!(
        git(&workspace.path, &["rev-parse", "HEAD"]).trim(),
        fixture.topic
    );
}

#[tokio::test]
async fn a_report_recorded_before_a_restart_still_moves_the_workspace() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    {
        let mut state = fixture.state.lock().unwrap();
        state.queued = vec![github_job(11, 1)];
        state.taken.insert(2, taken(21, 2, "rust"));
    }
    let (job, directory) = report(manager, 2).await;
    // A restart cut the follow short after it recorded run 2's job.
    let mut recorded = job.job.clone();
    let forge = manager.forges.item_forge(&job.job.run.url).await.unwrap();
    recorded.run = forge
        .job_run(&manager.forges.user_account(), RunId::new(2))
        .await
        .unwrap();
    let recorded = shoal_store::jobs::JobColumns::of(&recorded).unwrap();
    let id = job.id.clone();
    (manager.store)
        .write(move |db| {
            db.execute(
                "UPDATE ci_jobs SET job=?2,handle=?3 WHERE id=?1",
                rusqlite::params![id, recorded.job, recorded.handle],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    manager.runner.follow_taken_jobs(&**manager).await.unwrap();
    assert!(directory.join("prepared").exists());
    let workspace = manager
        .spaces
        .workspace_by_id(&job.workspace_id)
        .await
        .unwrap();
    assert_eq!(
        git(&workspace.path, &["rev-parse", "HEAD"]).trim(),
        fixture.topic
    );
}

#[tokio::test]
async fn stopping_a_job_before_its_report_is_followed_cancels_the_reported_run() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    fixture.state.lock().unwrap().queued = vec![github_job(11, 1)];
    let (job, _) = report(manager, 2).await;
    let cancelled = (manager.runner)
        .cancel_job_in(
            &**manager,
            &SpaceSelector::id(&job.workspace_id),
            JobStop::Stop,
        )
        .await
        .unwrap();
    assert!(cancelled.unwrap().ends_with("/actions/runs/2"));
    assert_eq!(fixture.state.lock().unwrap().cancelled, ["2"]);
}

#[tokio::test]
async fn a_stop_holding_the_claim_from_before_the_follow_cancels_the_reported_run() {
    let fixture = github_fixture().await;
    let manager = &fixture.manager;
    {
        let mut state = fixture.state.lock().unwrap();
        state.queued = vec![github_job(11, 1)];
        state.taken.insert(2, taken(21, 2, "rust"));
    }
    let (stale, _) = report(manager, 2).await;
    // The follow records run 2 and answers while the stop holds the claim
    // it read before.
    manager.runner.follow_taken_jobs(&**manager).await.unwrap();
    let cancelled = manager.runner.cancel_job_run(&stale).await.unwrap();
    assert!(cancelled.url().ends_with("/actions/runs/2"));
    assert_eq!(fixture.state.lock().unwrap().cancelled, ["2"]);
}
