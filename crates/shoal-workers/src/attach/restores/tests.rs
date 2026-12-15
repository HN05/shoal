use super::*;

fn entry(state: QueueState) -> QueueEntry {
    serde_json::from_value(serde_json::json!({
        "id": "q1",
        "kind": "restore",
        "repository_id": "repo",
        "name": "work",
        "agent": "claude",
        "issue_title": null,
        "state": state,
        "position": 1,
        "created_at": 0,
        "space_id": "space",
    }))
    .unwrap()
}

#[test]
fn a_restore_whose_agent_took_it_before_the_start_request_is_waited_for() {
    // The daemon started the conversion's restore after the attach read
    // it waiting, and its agent took it before the start request arrived.
    let started = left_meanwhile(entry(QueueState::Queued), &[]).unwrap();
    assert_eq!(started.state, QueueState::Starting);
    assert_eq!(started.position, None);
}

#[test]
fn a_refused_start_of_an_entry_still_in_the_queue_stands() {
    for state in [QueueState::Queued, QueueState::Failed] {
        let now = [entry(state)];
        assert!(left_meanwhile(entry(QueueState::Queued), &now).is_none());
    }
}
