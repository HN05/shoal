use super::*;
use crate::agent_operations::AgentOperation;
use crate::model::AgentRestart;
use crate::restarts::steps::RestartSteps;
use RestartState::{Begun, Renewing, Resumed, Settled, Waiting};
use shoal_protocol::config::permissions::PermissionChange;
use shoal_store::operation_kinds::OperationLifecycle;

fn record() -> RestartRecord {
    let AgentOperation::Restart(record) = serde_json::from_value(serde_json::json!({
        "execution": "old", "restart": {"wait": true, "change": {"set": {"push": "propose"}}}
    }))
    .unwrap();
    record
}

/// A request with `restart` for the agent that [`record`] restarts.
fn request(restart: AgentRestart) -> Recorded {
    Recorded {
        space_id: "space".into(),
        execution: "old".into(),
        restart,
        asked_by: None,
        begun: false,
    }
}

fn next(state: RestartState, event: Event<'_>) -> Next {
    decide(state, &record(), &event).next
}

const STATES: [RestartState; 5] = [Waiting, Begun, Settled, Renewing, Resumed];

#[test]
fn every_move_a_decision_makes_is_a_step_of_the_restart() {
    let (joining, agent) = (request(AgentRestart::default()), Agent::from("claude"));
    let (entry, new) = (QueueEntryId::generate(), ExecutionId::from("new"));
    let events = [
        Event::Begin,
        Event::Join(&joining, Waiter::Request),
        Event::Undelivered(0),
        Event::Waits("PID 7 survives"),
        Event::Settle,
        Event::HandOver(&agent, &[]),
        Event::Starts(&entry),
        Event::Resume,
        Event::Unresumed,
        Event::Registered(&new),
        Event::Started(None),
        Event::Followed(&new),
        Event::Failed(Reason("gone")),
        Event::Ended(None),
        Event::Ended(Some(Reason("gone"))),
    ];
    for state in STATES {
        for event in events {
            if let Next::Move(to) = next(state, event) {
                assert!(
                    RestartSteps::MOVES.contains(&(state, to)),
                    "{state} moves to {to} on {event:?}"
                );
            }
        }
    }
}

#[test]
fn a_reset_reaches_only_the_attempt_whose_stop_went_undelivered() {
    let again = record().begun_again();
    assert_eq!(again.attempt(), record().attempt() + 1);
    let stale = Event::Undelivered(record().attempt());
    assert_eq!(decide(Begun, &again, &stale).next, Next::Stay);
    assert_eq!(decide(Resumed, &again, &stale).next, Next::Stay);
    let current = Event::Undelivered(again.attempt());
    assert_eq!(decide(Begun, &again, &current).next, Next::Move(Waiting));
}

#[test]
fn a_restart_begins_only_while_it_waits() {
    let begun = decide(Waiting, &record(), &Event::Begin);
    assert_eq!(begun.record, Some(record().begun_again()));
    assert_eq!(begun.next, Next::Move(Begun));
    for state in [Begun, Settled, Renewing, Resumed] {
        assert_eq!(next(state, Event::Begin), Next::Stay, "{state}");
    }
}

#[test]
fn a_begun_restart_takes_a_newer_request_merging_its_change() {
    let newer = request(AgentRestart {
        in_place: true,
        change: Some(PermissionChange::assigned("merge=direct").unwrap()),
        ..Default::default()
    });
    let decision = decide(Begun, &record(), &Event::Join(&newer, Waiter::Request));
    assert_eq!(decision.next, Next::Stay);
    assert_eq!(
        decision.record,
        Some(record().joined(&newer, Waiter::Request))
    );
    assert_eq!(decision.answer, None);
    for state in [Waiting, Settled, Renewing, Resumed] {
        let decision = decide(state, &record(), &Event::Join(&newer, Waiter::Request));
        assert_eq!(decision.record, None, "{state}");
    }
}

#[test]
fn a_request_joining_a_restart_that_waits_hears_what_it_waits_for() {
    let waiting = record().waiting_for("PID 7 survives");
    let newer = request(AgentRestart::default());
    let decision = decide(Begun, &waiting, &Event::Join(&newer, Waiter::Request));
    let waits = Answer::Waits("PID 7 survives".into());
    assert_eq!(decision.answer, Some(waits));
}

#[test]
fn an_undelivered_restart_waits_for_the_watcher_again() {
    let decision = decide(Begun, &record(), &Event::Undelivered(0));
    assert_eq!(decision.next, Next::Move(Waiting));
    // Only the daemon's own action hears it; a request goes on waiting.
    assert_eq!(decision.answer, Some(Answer::Undelivered));
    assert_eq!(decision.follow_ups, FollowUps::wake(Wake::Agents));
    // A wrapper that runs the agent the restart resumed ends it.
    assert_eq!(next(Resumed, Event::Undelivered(0)), Next::Finish);
    for state in [Waiting, Settled, Renewing] {
        assert_eq!(next(state, Event::Undelivered(0)), Next::Stay, "{state}");
    }
}

#[test]
fn a_restart_that_waits_for_processes_records_and_answers_why() {
    for state in [Begun, Settled] {
        let decision = decide(state, &record(), &Event::Waits("PID 7 survives"));
        assert_eq!(decision.next, Next::Stay);
        let record = decision.record.unwrap();
        assert_eq!(record.waits(), Some("PID 7 survives"));
        assert_eq!(
            decision.answer,
            Some(Answer::Waits("PID 7 survives".into()))
        );
    }
}

#[test]
fn a_settled_restart_resumes_in_its_wrapper_or_goes_to_a_new_one() {
    assert_eq!(next(Begun, Event::Settle), Next::Move(Settled));
    let resumed = decide(Settled, &record().waiting_for("PID 7"), &Event::Resume);
    assert_eq!(resumed.next, Next::Move(Resumed));
    assert_eq!(resumed.record.unwrap().waits(), None);
    let agent = "claude".into();
    let earlier = ["first".into()];
    let handed = decide(Settled, &record(), &Event::HandOver(&agent, &earlier));
    assert_eq!(handed.next, Next::Move(Renewing));
    assert_eq!(handed.record, Some(record().handed_over(&agent, &earlier)));
    // Only a settled restart goes to a new wrapper.
    assert_eq!(next(Begun, Event::HandOver(&agent, &earlier)), Next::Stay);
}

#[test]
fn a_resume_that_never_reached_the_wrapper_leaves_the_restart_settled() {
    assert_eq!(next(Resumed, Event::Unresumed), Next::Move(Settled));
    for state in [Waiting, Begun, Settled, Renewing] {
        assert_eq!(next(state, Event::Unresumed), Next::Stay, "{state}");
    }
}

#[test]
fn a_new_wrapper_takes_the_restart_from_the_entry_that_started_it() {
    let handed = record().handed_over(&"claude".into(), &[]);
    let entry = QueueEntryId::generate();
    let started = decide(Renewing, &handed, &Event::Starts(&entry));
    assert_eq!(started.record, Some(handed.started_by(&entry)));
    // A second start, as from a daemon that took over, keeps the first.
    let again = Event::Starts(&QueueEntryId::generate());
    assert_eq!(
        decide(Renewing, &handed.started_by(&entry), &again).record,
        None
    );
    let new = "new".into();
    let registered = decide(Renewing, &handed, &Event::Registered(&new));
    assert_eq!(registered.next, Next::Move(Resumed));
    assert_eq!(registered.record, Some(record().following(&new)));
}

#[test]
fn a_resumed_restart_ends_once_its_agent_starts_answering_where_it_runs() {
    let decision = decide(Resumed, &record(), &Event::Started(None));
    assert_eq!(decision.next, Next::Finish);
    assert_eq!(decision.answer, Some(Answer::Ran(None)));
    // A newer restart kept for the agent waits for this one.
    assert_eq!(decision.follow_ups, FollowUps::wake(Wake::Agents));
    // A start before the resume is not the restarted agent's.
    for state in [Waiting, Begun, Settled, Renewing] {
        assert_eq!(next(state, Event::Started(None)), Next::Stay, "{state}");
    }
}

#[test]
fn a_failed_restart_under_way_ends_answering_why() {
    for state in [Begun, Settled, Renewing, Resumed] {
        let decision = decide(state, &record(), &Event::Failed(Reason("gone")));
        assert_eq!(decision.next, Next::Finish, "{state}");
        assert_eq!(decision.answer, Some(Answer::Failed("gone".into())));
    }
    assert_eq!(next(Waiting, Event::Failed(Reason("gone"))), Next::Stay);
}

#[test]
fn a_restart_follows_its_agent_whatever_its_state() {
    for state in STATES {
        let decision = decide(state, &record(), &Event::Followed(&"new".into()));
        assert_eq!(decision.next, Next::Stay);
        assert_eq!(decision.record, Some(record().following(&"new".into())));
    }
}

#[test]
fn a_restart_ends_whatever_its_state_waking_the_one_kept_after_it() {
    let replaced = "a newer request or a cancel replaced the restart";
    for state in STATES {
        for (failure, heard) in [(None, replaced), (Some(Reason("gone")), "gone")] {
            let decision = decide(state, &record(), &Event::Ended(failure));
            assert_eq!(decision.next, Next::Finish, "{state}");
            let wakes = FollowUps::wake_if(state.under_way(), Wake::Agents);
            assert_eq!(decision.follow_ups, wakes, "{state}");
            // A request that still waits for it hears why.
            let answer = Answer::Failed(heard.into());
            assert_eq!(decision.answer, Some(answer), "{state}");
        }
    }
}
