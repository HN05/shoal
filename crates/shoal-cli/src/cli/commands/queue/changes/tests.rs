use super::*;

fn waiting(held_by: serde_json::Value) -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": "q1",
        "kind": "job",
        "repository_id": "repo",
        "name": "rust",
        "agent": "",
        "issue_title": null,
        "state": "queued",
        "position": 1,
        "created_at": 0,
        "wait": {"state": "held", "held_by": held_by},
    }))
    .unwrap()
}

#[test]
fn a_start_that_runs_the_seed_build_first_says_its_work_waits_on() {
    let text = started_text(&waiting(serde_json::json!({"reason": "seed_build"})));
    assert!(text.contains("seed build rust waits for"), "{text}");
}

#[test]
fn a_start_says_the_entry_starts() {
    let text = started_text(&waiting(serde_json::json!({"reason": "max_jobs"})));
    assert!(text.starts_with("Starting rust from"), "{text}");
}
