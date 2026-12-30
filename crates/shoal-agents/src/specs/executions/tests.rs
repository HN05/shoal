use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[test]
fn the_corpus_replays_against_the_decisions() {
    let corpus = corpus("executions").unwrap();
    replay().corpus(&corpus).unwrap();
}

/// A reattaching wrapper that ignored the stop recorded before the daemon
/// restarted.
fn reattach_running(code: &mut Code, _: &Picks) -> Result<()> {
    code.recorded = Some(ExecutionState::Running);
    code.connection = Some(Connection::reattached(None, true, false));
    Ok(())
}

#[test]
fn a_decision_that_disagrees_with_the_spec_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "reattach" => (name, reattach_running as Action<Code>),
        _ => (name, action),
    });
    let replay = Replay::new(Code::default, observe, actions);

    let error = replay.dir(&corpus("executions").unwrap()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("action `reattach`"), "{message}");
    assert!(
        message.contains("disagrees with the spec at .phase"),
        "{message}"
    );
}

/// Asserts that the connection that reported the exit `before` leads to takes
/// `step`, and that none does once the store refused the end.
#[track_caller]
fn assert_only_the_connection_takes(before: &[Action<Code>], step: Action<Code>) {
    let picks = Picks::default();
    let mut code = Code::default();
    for action in before {
        action(&mut code, &picks).unwrap();
    }
    step(&mut code.clone(), &picks).unwrap();

    end_unrecorded(&mut code, &picks).unwrap();

    let error = step(&mut code, &picks).unwrap_err();
    assert_eq!(error.to_string(), "no exit was reported");
}

#[test]
fn an_unrecorded_end_stops_no_survivors() {
    // The orders fresh seeds 949837036 and 1023204505 took.
    let paused: &[Action<Code>] = &[init, pauses, command_exits, report_exit];
    let exited: &[Action<Code>] = &[init, command_exits, report_exit];
    for before in [paused, exited] {
        assert_only_the_connection_takes(before, stop_survivors);
    }
}

#[test]
fn an_unrecorded_end_is_not_verified() {
    let finished: &[Action<Code>] = &[init, command_exits, report_exit];
    let stopping: &[Action<Code>] = &[init, command_exits, report_exit, stop_survivors];
    for before in [finished, stopping] {
        assert_only_the_connection_takes(before, verify);
    }
}

/// Replays the traces of random seeds that CI's fresh-trace job writes
/// into the directory `SHOAL_REPLAY_TRACES` names.
#[test]
#[ignore = "scripts/spec_traces.py fresh runs it"]
fn fresh_traces_replay() {
    let traces = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names no traces");
    replay().dir(Path::new(&traces)).unwrap();
}
