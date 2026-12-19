use super::*;
use serde_json::json;

#[test]
fn web_job_locations_are_repository_bound_and_use_indices() {
    let forge = ForgeRepo::parse("https://forge.example/team/repo").unwrap();
    let http = ForgeRepo::parse("http://forge.example/team/repo").unwrap();
    for target in [
        "/team/repo/actions/runs/2765/jobs/1",
        "https://forge.example/team/repo/actions/runs/2765/jobs/1",
        "http://forge.example/team/repo/actions/runs/2765/jobs/1",
    ] {
        assert_eq!(
            job_location(&forge, target).unwrap(),
            (RunNumber::new(2765), 1)
        );
        assert_eq!(
            job_location(&http, target).unwrap(),
            (RunNumber::new(2765), 1)
        );
    }
    for target in [
        "https://evil.example/team/repo/actions/runs/2765/jobs/1",
        "/other/repo/actions/runs/2765/jobs/1",
        "/team/repo/actions/runs/0/jobs/1",
        "/team/repo/actions/runs/2765/jobs/1/logs",
    ] {
        assert!(job_location(&forge, target).is_err(), "{target}");
    }
    assert_eq!(
        job_url(&http, "/team/repo/actions/runs/2765/jobs/1"),
        "http://forge.example/team/repo/actions/runs/2765/jobs/1"
    );
    let runs =
        json!({"workflow_runs": [{"id": 9331, "index_in_repo": 2765, "commit_sha": "head"}]});
    assert_eq!(
        run_id(&runs, RunNumber::new(2765), Some("head")).unwrap(),
        RunId::new(9331)
    );
    let older = run_id(&runs, RunNumber::new(2765), Some("other")).unwrap_err();
    assert!(older.is::<OlderRun>());
    assert!(
        !rerun_error(older).is::<OlderRun>(),
        "a rerun says what to do"
    );
    assert_eq!(
        run_id(&runs, RunNumber::new(2765), None).unwrap(),
        RunId::new(9331)
    );
    // A force push can leave a PR run's commit_sha on the earlier head.
    let payload = json!({"pull_request": {"number": 8, "head": {"sha": "head"}}});
    let runs = json!({"workflow_runs": [{
        "id": 9331, "index_in_repo": 2765, "commit_sha": "earlier",
        "event": "pull_request", "event_payload": payload.to_string(),
    }]});
    assert_eq!(
        run_id(&runs, RunNumber::new(2765), Some("head")).unwrap(),
        RunId::new(9331)
    );
    assert!(run_id(&runs, RunNumber::new(2765), Some("earlier")).is_err());
    // A pull_request_target run ran on the base branch's commit and posts its
    // statuses on the PR's head.
    let runs = json!({"workflow_runs": [{
        "id": 9331, "index_in_repo": 2765, "commit_sha": "base", "event": "pull_request",
        "trigger_event": "pull_request_target", "event_payload": payload.to_string(),
    }]});
    assert_eq!(
        run_id(&runs, RunNumber::new(2765), Some("head")).unwrap(),
        RunId::new(9331)
    );
    let jobs = json!([{"id": 18344, "name": "gate", "run_id": 9331, "status": "success"},
        {"id": 18345, "name": "rust", "run_id": 9331, "status": "failure", "task_id": 9850,
            "attempt": 3}]);
    assert_eq!(
        failed_job_at(&jobs, 1, RunId::new(9331)).unwrap(),
        Rerun {
            id: JobId::new(18345),
            name: "rust".into(),
            attempt: Some(3)
        }
    );
    assert!(failed_job_at(&jobs, 0, RunId::new(9331)).is_err());
    assert!(failed_job_at(&jobs, 1, RunId::new(7)).is_err());
}

#[test]
fn failed_steps_are_the_marked_or_unfinished_step() {
    let long = format!(
        "⭐ Run Main Test\n{}\n⚙️ [runner]: exitcode '1': failure\n",
        "🦀".repeat(10_000)
    );
    assert_eq!(failed_step(&long).as_deref(), Some("Main Test"));
    let marked = "⭐ Run Main Checkout\n  ✅  Success - Main Checkout\n⭐ Run Main Test\n\
                  test result: FAILED\n  ❌  Failure - Main Test\n⚙️ [runner]: exitcode '101': failure\n";
    assert_eq!(failed_step(marked).as_deref(), Some("Main Test"));
    let unmarked = "⭐ Run Main Checkout\n  ✅  Success - Main Checkout\nrustc 1.98.1\n\
                    test result: FAILED\n⚙️ [runner]: exitcode '101': failure\n🏁  Job failed\n";
    assert_eq!(failed_step(unmarked), None);
}

#[test]
fn a_job_log_without_the_runner_s_end_was_cut_off() {
    let start = "⭐ Run Main cargo nextest run\n   Compiling shoal-cli v0.16.0\n";
    let reported = format!(
        "{start}error: test run failed\n⚙️ [runner]: RUN exit status 100\n🏁  Job failed\n\
         Job 'rust' failed\n"
    );
    let cancelled = format!(
        "{start}⚙️ [runner]: this step has been cancelled: ctx: context canceled, exec: RUN \
         signal: killed\n🏁  Job failed\ncontext canceled\n"
    );
    assert_eq!(job_ending(&reported), JobEnding::Reported);
    assert_eq!(job_ending(&cancelled), JobEnding::Cancelled);
    assert_eq!(job_ending(start), JobEnding::CutOff);
}

#[test]
fn listed_failed_steps_are_the_first_step_marked_failing() {
    let job = |steps: Value| json!({"id": 7, "steps": steps});
    let listed = job(json!([
        {"name": "Set up job", "number": 0, "status": "success"},
        {"name": "cargo test", "number": 1, "status": "failure"},
        {"name": "Complete job", "number": 2, "status": "failure"}
    ]));
    assert_eq!(failed_listed_step(&listed).as_deref(), Some("cargo test"));
    let cancelled = job(json!([
        {"name": "cargo test", "number": 1, "status": "cancelled"}
    ]));
    assert_eq!(failed_listed_step(&cancelled), None);
    // Forgejo before 17 lists no steps.
    assert_eq!(failed_listed_step(&json!({"id": 7})), None);
}
