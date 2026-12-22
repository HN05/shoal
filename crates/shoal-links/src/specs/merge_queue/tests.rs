use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[test]
fn the_corpus_replays_against_the_decision() {
    let corpus = corpus("merge_queue").unwrap();
    replay().corpus(&corpus).unwrap();
}

fn decide_to_wait(code: &mut Code, picks: &Picks) -> Result<()> {
    let read = code.forge.queue.clone();
    *code.decision(picks)? = Some((Step::Wait, read));
    Ok(())
}

#[test]
fn a_decision_that_disagrees_with_the_spec_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "decide" => (name, decide_to_wait as Action<Code>),
        _ => (name, action),
    });
    let replay = Replay::new(Code::default, observe, actions);

    let error = replay.dir(&corpus("merge_queue").unwrap()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("action `decide`"), "{message}");
}

/// Replays the traces of random seeds that CI's fresh-trace job writes
/// into the directory `SHOAL_REPLAY_TRACES` names.
#[test]
#[ignore = "CI's fresh-trace job runs it on traces it writes"]
fn fresh_traces_replay() {
    let directory = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names the traces");
    replay().dir(Path::new(&directory)).unwrap();
}
