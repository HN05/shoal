use super::*;
use crate::{state::AgentState, time::UnixTime};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::{EndCause, Load};
use shoal_protocol::executions::TrackedAgent;

/// The cause memory pressure saves.
fn memory() -> EndCause {
    EndCause::Pressure { load: Load::Memory }
}

fn stopped(cause: Option<EndCause>, turn: Option<AgentState>) -> Record {
    Record {
        turn,
        ..Record::new(
            &TrackedAgent::named("claude"),
            cause.as_ref(),
            Stage::Stopped,
            None,
        )
    }
}

#[test]
fn a_restored_session_learns_why_and_when_it_stopped_and_what_the_stop_ended() {
    let at = UnixTime::from_seconds(1_800_000_000);
    let record = stopped(Some(memory()), None);
    let stop = Stop::of(&record, Some(at));
    assert_eq!(
        stop,
        Stop {
            cause: Some(memory()),
            at: Some(at),
        }
    );
    // A stop whose turn is unknown came mid-turn.
    let stopped = Ending {
        stop: Some(&stop),
        turn: None,
    };
    let prompt = resumed_prompt(stopped, Some("handoff")).unwrap();
    assert!(prompt.contains(&at.local_minutes()), "{prompt}");
    assert!(prompt.contains("critical memory pressure"), "{prompt}");
    assert!(prompt.ends_with("\n\nhandoff"), "{prompt}");
    // Without a stop to describe, it is still told to continue.
    let unrecorded = resumed_prompt(Ending::default(), None).unwrap();
    assert!(unrecorded.starts_with("Continue"), "{unrecorded}");
}

#[test]
fn a_session_that_ended_between_turns_is_told_only_its_handoff() {
    let stop = Stop::default();
    for stop in [Some(&stop), None] {
        let between = Ending {
            stop,
            turn: Some(AgentState::Idle),
        };
        assert_eq!(resumed_prompt(between, None), None);
        assert_eq!(
            resumed_prompt(between, Some("handoff")).as_deref(),
            Some("handoff")
        );
        // An agent that exited or stopped mid-turn is told to continue.
        let working = Ending {
            stop,
            turn: Some(AgentState::Working),
        };
        assert!(resumed_prompt(working, None).is_some());
    }
}

#[test]
fn a_stopped_agent_kept_as_a_last_session_keeps_its_turn_and_stop() {
    let at = UnixTime::from_seconds(1_800_000_000);
    let record = stopped(Some(EndCause::UserStop), Some(AgentState::Idle));
    let last = record.into_last_session(ExecutionId::from("execution"), Some(at));
    assert_eq!(last.execution, "execution");
    assert!(!last.ending().mid_turn());
    let stop = last.stop.unwrap();
    assert_eq!(stop.cause, Some(EndCause::UserStop));
    assert_eq!(stop.at, Some(at));
}

#[test]
fn copied_records_keep_their_mark_where_they_move() {
    let record: Record =
        serde_json::from_str(r#"{"agent":"claude","session":"s1","mode":"worker"}"#).unwrap();
    assert_eq!(record.copied, None);
    let copied = Record {
        copied: Some(Copied {
            earlier_files: true,
            held_elsewhere: false,
        }),
        ..record
    };
    let moved = copied.clone().moved();
    assert_eq!(moved.session, None);
    assert_eq!(moved.copied, copied.copied);
}

/// An agent the OOM killer ended is told of it, between turns too, before
/// its handoff.
#[test]
fn a_session_the_oom_killer_ended_is_told_of_it() {
    let stop = Stop {
        cause: Some(EndCause::OomKill),
        at: None,
    };
    for turn in [AgentState::Idle, AgentState::Working] {
        let ending = Ending {
            stop: Some(&stop),
            turn: Some(turn),
        };
        let prompt = resumed_prompt(ending, Some("handoff")).unwrap();
        assert!(prompt.contains("the OOM killer ended it"), "{prompt}");
        assert!(prompt.contains("shoal run"), "{prompt}");
        assert!(prompt.ends_with("\n\nhandoff"), "{prompt}");
        assert_eq!(prompt.contains("Continue"), turn == AgentState::Working);
    }
}

/// A space's saved entries come to its stopped agents, its last sessions
/// and its stopped commands, and only a stopped agent's record tells why it
/// stopped.
#[test]
fn saved_entries_list_agents_sessions_and_commands_apart() {
    let at = UnixTime::from_seconds(1_800_000_000);
    let entry = |execution: &str, value| SavedEntry {
        execution: execution.into(),
        saved_at: at,
        restorer: Restorer::User,
        claimed: false,
        value,
    };
    let record = stopped(Some(memory()), Some(AgentState::Idle));
    let last = record.clone().into_last_session("exited".into(), Some(at));
    let entries = [
        entry("stopped", SavedValue::Stopped(Box::new(record))),
        entry("exited", SavedValue::LastSession(Box::new(last))),
        entry("command", SavedValue::Command(vec!["make".into()])),
    ];
    let saved = Saved::of_entries(&entries);
    let [agent] = saved.agents.as_slice() else {
        panic!("one stopped agent: {saved:?}");
    };
    assert_eq!(agent.cause, Some(memory()));
    assert!(agent.idle && !agent.waits_in_wrapper);
    assert_eq!(agent.stopped_at, Some(at));
    let [session] = saved.sessions.as_slice() else {
        panic!("one last session: {saved:?}");
    };
    assert_eq!(
        (session.id.as_str(), session.cause.as_ref()),
        ("exited", None)
    );
    let [command] = saved.commands.as_slice() else {
        panic!("one stopped command: {saved:?}");
    };
    assert_eq!(command.argv, ["make"]);
}
