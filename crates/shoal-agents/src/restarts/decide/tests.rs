use super::*;
use crate::agent_operations::AgentOperation;
use RestartState::{Begun, Waiting};

fn record() -> RestartRecord {
    let AgentOperation::Restart(record) = serde_json::from_value(serde_json::json!({
        "execution": "old", "restart": {"wait": true}
    }))
    .unwrap();
    record
}

fn next(state: RestartState, event: Event<'_>) -> Next {
    decide(state, &record(), &event).next
}

#[test]
fn a_restart_begins_only_while_it_waits() {
    assert_eq!(next(Waiting, Event::Begin), Next::Move(Begun));
    assert_eq!(next(Begun, Event::Begin), Next::Stay);
}

#[test]
fn an_undelivered_restart_waits_for_the_watcher_again() {
    let decision = decide(Begun, &record(), &Event::Undelivered);
    assert_eq!(decision.next, Next::Move(Waiting));
    assert_eq!(decision.follow_ups, FollowUps::wake(Wake::Agents));
    assert_eq!(next(Waiting, Event::Undelivered), Next::Stay);
}

#[test]
fn a_begun_restart_goes_on_until_its_options_are_applied() {
    assert_eq!(next(Begun, Event::Cancel), Next::Stay);
    assert_eq!(next(Begun, Event::Applied), Next::Finish);
    assert_eq!(next(Waiting, Event::Applied), Next::Stay);
}

#[test]
fn a_kept_restart_is_cancelled() {
    assert_eq!(next(Waiting, Event::Cancel), Next::Finish);
}

#[test]
fn a_restart_follows_its_agent_whatever_its_state() {
    for state in [Waiting, Begun] {
        let decision = decide(state, &record(), &Event::Followed(&"new".into()));
        assert_eq!(decision.next, Next::Stay);
        assert_eq!(decision.record, Some(record().following(&"new".into())));
    }
}

#[test]
fn a_restart_ends_whatever_its_state() {
    assert_eq!(next(Waiting, Event::Ended), Next::Finish);
    assert_eq!(next(Begun, Event::Ended), Next::Finish);
}
