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
fn a_start_that_runs_a_warming_first_says_its_work_stays_queued() {
    let held = serde_json::json!({"reason": "warming", "caches": ["target", "node"]});
    let text = started_text(&waiting(held));
    assert!(text.contains("the warming of target, node"), "{text}");
    assert!(text.contains("rust stays queued"), "{text}");
}

#[test]
fn a_start_says_the_entry_starts() {
    let entry = QueueEntry {
        state: QueueState::Starting,
        wait: None,
        ..waiting(serde_json::json!({"reason": "max_jobs"}))
    };
    let text = started_text(&entry);
    assert!(text.starts_with("Starting rust from"), "{text}");
}

#[test]
fn a_start_during_setup_says_the_entry_starts_once_that_ends() {
    let entry = QueueEntry {
        wait: Some(crate::model::EntryWait::Blocked),
        blockers: vec!["its setup".into()],
        ..waiting(serde_json::json!({"reason": "max_jobs"}))
    };
    let text = started_text(&entry);
    assert!(text.contains("starts once its setup ends"), "{text}");
}
