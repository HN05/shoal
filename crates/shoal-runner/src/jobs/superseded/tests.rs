use std::collections::BTreeMap;

use serde_json::json;
use shoal_forge_types::numbers::PullNumber;
use shoal_protocol::model::QueuedJob;

use super::pooled_pull_jobs;
use crate::daemon::WaitingEntry;

/// The job `handle` of a run for PR `pull`, or of a push without one.
fn job(handle: &str, pull: Option<u64>) -> QueuedJob {
    let trigger = match pull {
        Some(number) => json!({"pull": {"number": number}}),
        None => json!("other"),
    };
    serde_json::from_value(json!({
        "job": {"handle": handle, "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "commit": "abc", "trigger": trigger},
    }))
    .unwrap()
}

#[test]
fn the_pooled_jobs_of_a_pr_are_those_reported_that_no_entry_here_holds() {
    let entry = WaitingEntry {
        id: "entry".into(),
        name: "rust".parse().unwrap(),
        job: job("here", Some(12)),
        space: None,
    };
    let waiting = BTreeMap::from([(PullNumber::new(12), vec![entry])]);
    let reported = vec![
        job("here", Some(12)),
        job("pooled", Some(12)),
        job("push", None),
    ];

    let pooled = pooled_pull_jobs(reported, &waiting);
    let handles: Vec<(PullNumber, Vec<String>)> = (pooled.into_iter())
        .map(|(number, jobs)| (number, jobs.into_iter().map(|job| job.job.handle).collect()))
        .collect();
    assert_eq!(handles, [(PullNumber::new(12), vec!["pooled".to_owned()])]);
}
