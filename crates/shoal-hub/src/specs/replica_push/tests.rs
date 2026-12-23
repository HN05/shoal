use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[test]
fn the_corpus_replays_against_the_decisions() {
    let corpus = corpus("replica_push").unwrap();
    replay().corpus(&corpus).unwrap();
}

/// Snapshots a copy every time, as if the machine kept no batches.
fn send_snapshots(code: &mut Code, _: &Picks) -> Result<()> {
    send_with(code, |_, _, _| Resume::Snapshot)
}

#[test]
fn a_decision_that_disagrees_with_the_spec_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "sendBatch" => (name, send_snapshots as Action<Code>),
        _ => (name, action),
    });
    let replay = Replay::new(Code::new, observe, actions);

    let error = replay.dir(&corpus("replica_push").unwrap()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("action `sendBatch`"), "{message}");
}

/// Replays the traces of random seeds that CI's fresh-trace job writes
/// into the directory `SHOAL_REPLAY_TRACES` names.
#[test]
#[ignore = "CI's fresh-trace job runs it on traces it writes"]
fn fresh_traces_replay() {
    let directory = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names the traces");
    replay().dir(Path::new(&directory)).unwrap();
}
