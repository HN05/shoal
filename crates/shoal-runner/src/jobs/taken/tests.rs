use serde_json::json;

use super::*;

/// The job `name` of run `run`, carrying `lower_bound`.
fn job(run: u64, name: &str, lower_bound: Option<u64>) -> QueuedJob {
    let mut job: QueuedJob = serde_json::from_value(json!({
        "job": {"handle": "h", "id": 3, "run": run, "name": name, "labels": ["shoal"]},
        "run": {"url": format!("https://forge.example/team/repo/actions/runs/{run}"), "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap();
    job.lower_bound = lower_bound;
    job
}

#[test]
fn the_job_a_runner_was_registered_for_keeps_its_bound() {
    let claimed = job(7, "rust", Some(12));

    let taken = with_claimed_bound(job(7, "rust", None), &claimed);

    assert_eq!(taken.lower_bound, Some(12));
}

#[test]
fn another_job_a_runner_took_takes_no_bound() {
    let claimed = job(7, "rust", Some(12));

    assert_eq!(
        with_claimed_bound(job(8, "rust", Some(4)), &claimed).lower_bound,
        None
    );
    assert_eq!(
        with_claimed_bound(job(7, "docs", Some(4)), &claimed).lower_bound,
        None
    );
}
