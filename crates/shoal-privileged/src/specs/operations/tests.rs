use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[test]
fn the_corpus_replays_against_the_decisions() {
    let corpus = corpus("operations").unwrap();
    replay().corpus(&corpus).unwrap();
}

/// A crash that loses the ledger's last write.
fn forgetful_crash(code: &mut Code, picks: &Picks) -> Result<()> {
    crash(code, picks)?;
    code.ledger = Ledger::default();
    Ok(())
}

#[test]
fn a_decision_that_disagrees_with_the_spec_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "crash" => (name, forgetful_crash as Action<Code>),
        _ => (name, action),
    });
    let replay = Replay::new(Code::default, observe, actions);

    let error = replay.dir(&corpus("operations").unwrap()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("action `crash`"), "{message}");
}

/// Replays the traces of random seeds that CI's fresh-trace job writes
/// into the directory `SHOAL_REPLAY_TRACES` names.
#[test]
#[ignore = "CI's fresh-trace job runs it on traces it writes"]
fn fresh_traces_replay() {
    let directory = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names the traces");
    replay().dir(Path::new(&directory)).unwrap();
}
