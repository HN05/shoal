use serde_json::json;

use super::*;

/// Entries as their records keep them: a CI job of each shape, a launch in
/// a space of a repository, a starting launch scoped to a chat, and a
/// restore, as their migration sample's rows hold them.
pub(crate) fn samples() -> Vec<StoredQueueEntry> {
    let mut entries: Vec<StoredQueueEntry> = (crate::jobs::tests::samples().into_iter())
        .zip(0..)
        .map(|(job, at)| {
            serde_json::from_value(json!({
                "id": format!("job-{at}"),
                "number": at + 1,
                "kind": "job",
                "state": "queued",
                "job": job,
                "handle": format!("attempt-{at}"),
            }))
            .unwrap()
        })
        .collect();
    let rest = json!([
        {"id": "launch-0", "number": 4, "kind": "launch", "state": "queued",
            "repository_id": "app", "space_id": "work", "scope_space_id": "chat"},
        {"id": "launch-1", "number": 5, "kind": "launch", "state": "starting",
            "scope_space_id": "chat"},
        {"id": "restore-0", "number": 6, "kind": "restore", "state": "queued",
            "repository_id": "app", "execution_id": "run-0", "space_id": "work"},
    ]);
    entries.extend(serde_json::from_value::<Vec<StoredQueueEntry>>(rest).unwrap());
    entries
}

#[test]
fn a_launch_with_a_space_has_no_scope_and_a_job_gives_back_its_handle() {
    let samples = samples();
    let by_id = |id: &str| {
        (samples.iter())
            .find(|entry| entry.id.as_str() == id)
            .unwrap()
    };
    assert_eq!(by_id("launch-0").launch_scope(), None);
    assert_eq!(by_id("launch-1").launch_scope(), Some(&"chat".into()));
    let job = by_id("job-1").queued_job().expect("a job");
    assert_eq!(job.job.handle, "attempt-1");
    assert!(by_id("restore-0").queued_job().is_none());
}
