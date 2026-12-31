use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[test]
fn the_corpus_replays_against_the_decisions() {
    let corpus = corpus("worktree_sync").unwrap();
    replay().corpus(&corpus).unwrap();
}

fn kept_nothing(code: &mut Code, picks: &Picks) -> Result<()> {
    let name = picked(picks, "r")?;
    let kept = code.replica(&name)?.kept.clone();
    apply_answer(code, picks)?;
    code.replica(&name)?.kept = kept;
    Ok(())
}

#[test]
fn a_replica_that_keeps_nothing_aside_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "applyAnswer" => (name, kept_nothing as Action<Code>),
        _ => (name, action),
    });
    let replay = Replay::new(Code::default, observe, actions);

    let error = replay.dir(&corpus("worktree_sync").unwrap()).unwrap_err();

    let message = format!("{error:#}");
    assert!(message.contains("action `applyAnswer`"), "{message}");
}

/// CI's fresh-trace job writes the traces into the directory
/// `SHOAL_REPLAY_TRACES` names.
#[test]
#[ignore = "CI's fresh-trace job runs it on traces it writes"]
fn fresh_traces_replay() {
    let directory = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names the traces");
    replay().dir(Path::new(&directory)).unwrap();
}
