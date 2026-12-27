use serde_json::json;

use super::*;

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
fn a_record_of_the_same_job_keeps_its_bound() {
    let carried = job(7, "rust", Some(12));

    assert_eq!(
        with_bound_of(job(7, "rust", None), &carried).lower_bound,
        Some(12)
    );
}

#[test]
fn another_job_takes_no_bound() {
    let carried = job(7, "rust", Some(12));

    assert_eq!(
        with_bound_of(job(8, "rust", Some(4)), &carried).lower_bound,
        None
    );
    assert_eq!(
        with_bound_of(job(7, "docs", Some(4)), &carried).lower_bound,
        None
    );
}

#[test]
fn a_job_of_the_same_name_on_other_labels_takes_no_bound() {
    let on = |labels: &[&str], lower_bound| {
        let mut job = job(7, "rust", lower_bound);
        job.job.labels = labels.iter().map(|label| (*label).to_owned()).collect();
        job
    };
    let carried = on(&["shoal", "linux"], Some(12));

    let bound = |labels: &[&str]| with_bound_of(on(labels, Some(4)), &carried).lower_bound;

    assert_eq!(bound(&["linux", "shoal"]), Some(12));
    assert_eq!(bound(&["shoal"]), None);
    assert_eq!(bound(&["docker"]), None);
}
