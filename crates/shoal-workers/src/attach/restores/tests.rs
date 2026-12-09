use super::*;

fn found() -> Option<(SpaceId, String)> {
    Some(("space".into(), "work".into()))
}

fn settles(start: Start, found: Option<(SpaceId, String)>) -> Result<Option<String>, String> {
    let name = SpaceName::from("work");
    (settled(&name, &start, found))
        .map(|found| found.map(|(_, session)| session))
        .map_err(|error| format!("{error:#}"))
}

#[test]
fn an_entry_its_agent_took_waits_until_the_host_lists_the_agents_session() {
    let registered = || Start::Registered("space".into());

    assert_eq!(settles(registered(), None), Ok(None));
    assert_eq!(settles(registered(), found()), Ok(Some("work".into())));
}

#[test]
fn a_queued_entry_waits_for_its_agents_session() {
    assert_eq!(settles(Start::Queued(None), None), Ok(None));
    let queued = Start::Queued(Some("space".into()));
    assert_eq!(settles(queued, found()), Ok(Some("work".into())));
}

#[test]
fn an_entry_that_left_without_an_agent_is_refused_unless_its_session_runs() {
    let refused = settles(Start::Left, None).unwrap_err();
    assert!(refused.contains("did not start"), "{refused}");
    // A restore its waiting wrapper carried out leaves no record of the
    // workspace, and its agent runs again in the session it had.
    assert_eq!(settles(Start::Left, found()), Ok(Some("work".into())));
}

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
