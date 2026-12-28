use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[test]
fn the_corpus_replays_against_the_decisions() {
    let corpus = corpus("conversions").unwrap();
    replay().corpus(&corpus).unwrap();
}

fn stop_forgotten(_: &mut Code, _: &Picks) -> Result<()> {
    Ok(())
}

#[test]
fn a_decision_that_disagrees_with_the_spec_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "stopRecorded" => (name, stop_forgotten as Action<Code>),
        _ => (name, action),
    });
    let replay = Replay::new(Code::default, observe, actions);

    let error = replay.dir(&corpus("conversions").unwrap()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("action `stopRecorded`"), "{message}");
}

/// CI's fresh-trace job writes the traces into the directory
/// `SHOAL_REPLAY_TRACES` names.
#[test]
#[ignore = "CI's fresh-trace job runs it on traces it writes"]
fn fresh_traces_replay() {
    let directory = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names the traces");
    replay().dir(Path::new(&directory)).unwrap();
}
