use super::*;
use crate::execution::recovery::RecordExt as _;
use shoal_protocol::executions::TrackedAgent;

pub(crate) fn samples() -> Vec<SavedDetails> {
    let samples = serde_json::json!([
        {
            "kind": "agent",
            "agent": "claude",
            "mode": "worker",
            "saved_at": 1_700_000_000,
            "cause": {"kind": "pressure", "load": "memory"},
            "session": "s1",
            "turn": "idle",
            "for_load": true,
            "environment": {"HERDR_ENV": "1"}
        },
        {
            "kind": "agent",
            "agent": "codex",
            "model": {"model": "m1", "effort": "high"},
            "mode": "plan",
            "saved_at": 1_700_000_100,
            "exited": true,
            "copied": {"earlier_files": true},
            "converted": true,
            "handoff": {"told": "Carry on", "note": "note"}
        },
        {
            "kind": "agent",
            "agent": "claude",
            "model": {"model": "m2"},
            "mode": "worker",
            "saved_at": 1_700_000_150,
            "origin": {
                "host": "zmx", "group": "shoal", "place": "demo", "data": {"socket": "/run/zmx"},
                "owned": true, "instance": "16435:1795721037",
                "nested": {"host": "herdr", "place": "pane-1"}
            },
            "waiting": {"pid": 123, "birth": "Sat Nov 28 10:00:00 2026",
                "unique": {"boot": "b1", "id": 9}},
            "moved": true,
            "copied": {"held_elsewhere": true},
            "turn": "working"
        },
        {
            "kind": "agent",
            "agent": "claude",
            "model": {"effort": "low"},
            "mode": "worker",
            "saved_at": 1_700_000_160,
            "waiting": {"pid": 456, "birth": "Sat Nov 28 10:00:01 2026"},
            "copied": {},
            "handoff": {"told": "Carry on"},
            "turn": "waiting"
        },
        {"kind": "command", "argv": ["make", "test"], "saved_at": 1_700_000_200}
    ]);
    let agent = |extra: serde_json::Value| {
        let mut agent = serde_json::json!({
            "kind": "agent", "agent": "claude", "mode": "worker", "saved_at": 1_700_000_250,
        });
        agent
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        agent
    };
    let narrowed = (shoal_protocol::test_support::permission_narrowings().into_iter())
        .map(|narrowing| agent(serde_json::json!({"narrowing": narrowing})));
    let hosts = ["rex", "tmux", "zellij", "terminal"]
        .map(|host| agent(serde_json::json!({"origin": {"host": host}})));
    let samples = (samples.as_array().unwrap().iter().cloned())
        .chain(narrowed)
        .chain(hosts)
        .map(|sample| serde_json::from_value(sample).unwrap());
    let mut samples: Vec<SavedDetails> = samples.collect();
    let record = |cause| {
        Record::new(
            &TrackedAgent::named("claude"),
            Some(&cause),
            Stage::Stopped,
            None,
        )
    };
    let at = UnixTime::from_seconds(1_700_000_300);
    samples.extend(
        (shoal_protocol::test_support::end_causes::samples().into_iter())
            .map(|cause| SavedDetails::Agent(Box::new(AgentDetails::of_record(record(cause), at)))),
    );
    let restarts = [
        serde_json::json!({"fresh": true}),
        serde_json::json!({"prompt": "Check disk usage"}),
    ]
    .map(|restart| agent(serde_json::json!({"restart": restart})));
    samples.extend(restarts.map(|sample| serde_json::from_value(sample).unwrap()));
    samples
}

fn memory() -> EndCause {
    EndCause::Pressure {
        load: shoal_protocol::agent_ends::Load::Memory,
        reading: None,
    }
}

#[test]
fn a_last_session_of_an_agent_that_exited_keeps_no_stop() {
    let at = UnixTime::from_seconds(1_700_000_000);
    let record = Record::new(&TrackedAgent::named("claude"), None, Stage::Stopped, None);
    let exited = LastSession {
        stop: None,
        ..record.into_last_session("exited".into(), Some(at))
    };
    let details = AgentDetails::of_last_session(exited, at);
    assert!(details.exited);
    assert_eq!(details.last_session("exited".into()).stop, None);
}

#[test]
fn a_record_round_trips_through_its_details() {
    let at = UnixTime::from_seconds(1_700_000_000);
    let record = Record {
        session: Some("s1".into()),
        turn: Some(AgentState::Working),
        ..Record::new(
            &TrackedAgent::named("claude"),
            Some(&EndCause::UserStop),
            Stage::Stopping,
            None,
        )
    };
    let details = AgentDetails::of_record(record.clone(), at);
    assert_eq!(details.record(Stage::Stopping), record);
}

#[test]
fn a_later_save_keeps_the_fields_the_earlier_named() {
    let at = UnixTime::from_seconds(1_700_000_000);
    let agent = TrackedAgent::named("claude");
    let earlier = Record {
        session: Some("s1".into()),
        turn: Some(AgentState::Idle),
        ..Record::new(&agent, Some(&memory()), Stage::Stopping, None)
    };
    let earlier = AgentDetails::of_record(earlier, at);
    let later = AgentDetails::of_record(Record::new(&agent, None, Stage::Stopped, None), at);

    let saved = later.over(&earlier);

    assert_eq!(saved.cause, Some(memory()));
    assert_eq!(saved.session, Some("s1".into()));
    assert_eq!(saved.turn, Some(AgentState::Idle));
}

fn told(fresh: bool, prompt: Option<&str>) -> RestartBrief {
    RestartBrief {
        fresh,
        prompt: prompt.map(str::to_owned),
    }
}

fn saved_session() -> AgentDetails {
    let record = Record {
        session: Some("s1".into()),
        handoff: Some(HandoffBrief {
            told: "Carry on".into(),
            note: None,
        }),
        ..Record::new(&TrackedAgent::named("claude"), None, Stage::Stopped, None)
    };
    AgentDetails::of_record(record, UnixTime::from_seconds(1_700_000_000))
}

#[test]
fn only_a_fresh_restart_drops_the_saved_conversation() {
    let prompted = saved_session().restarted_with(told(false, Some("Check")));
    assert_eq!(prompted.session, Some("s1".into()));
    assert!(prompted.handoff.is_some());
    let fresh = saved_session().restarted_with(told(true, None));
    assert_eq!((fresh.session, fresh.handoff), (None, None));
}

#[test]
fn a_restart_keeps_what_an_earlier_one_never_told_the_agent() {
    let untold = saved_session().restarted_with(told(true, Some("First")));
    let again = untold.clone().restarted_with(told(false, None));
    assert_eq!(again.restart, Some(told(true, Some("First"))));
    let newer = untold.restarted_with(told(false, Some("Second")));
    assert_eq!(newer.restart, Some(told(true, Some("Second"))));
}

#[test]
fn a_later_save_does_not_bring_the_cleared_conversation_back() {
    let cleared = saved_session().restarted_with(told(true, Some("Check")));
    let saved = saved_session().over(&cleared);
    assert_eq!(saved.session, None);
    assert_eq!(saved.restart, Some(told(true, Some("Check"))));
}
