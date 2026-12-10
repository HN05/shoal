use serde_json::json;

use crate::stand_in::Fixture;

#[tokio::test]
async fn the_sweep_keeps_the_directory_of_a_recorded_claim() {
    let fixture = Fixture::new("").await;
    let job = serde_json::from_value(json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    // A recorded claim no claim runs for keeps its job's directory.
    let claim = fixture.record_claim("claimed", &job, None, None).await;
    let kept = fixture.runner.job_directory(&claim.id);
    let stray = fixture.runner.job_directory(&"stray".into());
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::create_dir_all(&stray).unwrap();

    fixture
        .runner
        .remove_unclaimed_job_directories()
        .await
        .unwrap();

    assert!(kept.exists());
    assert!(!stray.exists());
}

#[tokio::test]
async fn the_sweep_keeps_the_directory_of_a_job_being_claimed() {
    let fixture = Fixture::new("").await;
    // Its claim writes its files before it records the job's claim.
    let entry = "claiming".into();
    let directory = fixture.runner.job_directory(&entry);
    std::fs::create_dir_all(&directory).unwrap();
    let claiming = fixture.runner.begin_claim(&entry).await.unwrap().unwrap();

    assert!(fixture.runner.begin_claim(&entry).await.unwrap().is_none());
    (fixture.runner.remove_unclaimed_job_directories())
        .await
        .unwrap();
    assert!(directory.exists());

    claiming.release().await.unwrap();
    (fixture.runner.remove_unclaimed_job_directories())
        .await
        .unwrap();
    assert!(!directory.exists());
}

#[tokio::test]
async fn the_container_sweep_spares_the_jobs_still_claimed() {
    let runtime = crate::stand_in::containers::Runtime::default();
    let supplied = runtime.clone();
    let fixture = Fixture::supplying("", move |daemon| {
        daemon.job_containers = Box::new(supplied);
    })
    .await;
    let job = serde_json::from_value(json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "build", "labels": ["docker"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    let claim = fixture.record_claim("claimed", &job, None, None).await;

    fixture.runner.sweep_job_containers(&*fixture.daemon).await;

    let sweeps = runtime.sweeps.lock().unwrap().clone();
    assert_eq!(
        sweeps,
        [std::collections::HashSet::from([claim.workspace_id])]
    );
}
