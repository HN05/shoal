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

#[test]
fn a_restore_the_daemon_started_before_the_attach_asked_is_waited_for() {
    // The conversion's restore started between the attach's read of the
    // queue and its start request, which the daemon refused.
    assert!(started_meanwhile(Some(QueueState::Starting)));
    // Its agent took it before the attach read the queue again.
    assert!(started_meanwhile(None));
}

#[test]
fn a_refused_start_of_an_entry_still_waiting_or_failed_stands() {
    assert!(!started_meanwhile(Some(QueueState::Queued)));
    assert!(!started_meanwhile(Some(QueueState::Failed)));
}
