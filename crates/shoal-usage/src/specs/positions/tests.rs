use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[test]
fn the_corpus_replays_against_the_decisions() {
    let corpus = corpus("positions").unwrap();
    replay().corpus(&corpus).unwrap();
}

/// A commit that records a late finish over a resumed session.
fn commit_late(code: &mut Code, _: &Picks) -> Result<()> {
    let (execution, step) = code.reading.take().context("no reading under way")?;
    if step == Step::Finish {
        let previous = code.position.take();
        let ran = (&agent(), &execution);
        let mut ended = Position::after_end(previous, (&space(), &session()), ran);
        ended.stage = Stage::Finished;
        code.position = Some(ended);
    }
    Ok(())
}

#[test]
fn a_decision_that_disagrees_with_the_spec_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "commitReading" => (name, commit_late as Action<Code>),
        _ => (name, action),
    });
    let replay = Replay::new(Code::default, observe, actions);

    let error = replay.dir(&corpus("positions").unwrap()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("action `commitReading`"), "{message}");
}

/// Replays the traces of random seeds that CI's fresh-trace job writes
/// into the directory `SHOAL_REPLAY_TRACES` names.
#[test]
#[ignore = "CI's fresh-trace job runs it on traces it writes"]
fn fresh_traces_replay() {
    let directory = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names the traces");
    replay().dir(Path::new(&directory)).unwrap();
}
