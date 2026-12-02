use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[test]
fn the_corpus_replays_against_the_decisions() {
    let replay = replay(Decisions::SHOAL);

    let replayed = replay.dir(&corpus("spaces").unwrap()).unwrap();

    replayed.covers(&replay).unwrap();
}

/// A completion that ignores the cleanup `shoal done` requests.
fn without_cleanup(
    done: Done,
    head: CommitId,
    results: Vec<HandedBack>,
    cleanup_by_default: bool,
) -> Completion {
    let done = Done {
        cleanup: false,
        ..done
    };
    decide::completion(done, head, results, cleanup_by_default)
}

#[test]
fn a_decision_that_disagrees_with_the_spec_fails_the_replay() {
    let decisions = Decisions {
        completion: without_cleanup,
        ..Decisions::SHOAL
    };

    let error = replay(decisions)
        .dir(&corpus("spaces").unwrap())
        .unwrap_err();

    let message = format!("{error:#}");
    assert!(
        message.contains("action `done`") && message.contains("at .st.work."),
        "{message}"
    );
}

#[test]
#[ignore = "replays the traces CI's fresh-trace job writes"]
fn fresh_traces_replay_against_the_decisions() {
    let dir = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names the traces");

    replay(Decisions::SHOAL).dir(Path::new(&dir)).unwrap();
}
