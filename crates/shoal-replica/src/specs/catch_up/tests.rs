use std::path::Path;

use shoal_core::test_support::replay::{REPLAY_TRACES, corpus};

use super::*;

#[test]
fn the_corpus_replays_against_the_decisions() {
    let corpus = corpus("catch_up").unwrap();
    replay().corpus(&corpus).unwrap();
}

/// Resumes from any cursor of the hub's log, even below its expiry point.
fn ignoring_expiry(catch_up: &CatchUp, served: &Served) -> Answer {
    let unexpired = Served {
        expired_through: Sequence::START,
        ..served.clone()
    };
    answer(catch_up, &unexpired)
}

fn answer_ignoring_expiry(code: &mut Code, _: &Picks) -> Result<()> {
    answer_with(code, ignoring_expiry)
}

fn forward_ignoring_expiry(code: &mut Code, _: &Picks) -> Result<()> {
    forward_with(code, ignoring_expiry)
}

#[test]
fn a_decision_that_disagrees_with_the_spec_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "answer" => (name, answer_ignoring_expiry as Action<Code>),
        "forward" => (name, forward_ignoring_expiry as Action<Code>),
        _ => (name, action),
    });

    let message = disagreement(actions);

    let named = ["action `answer`", "action `forward`"];
    assert!(
        named.iter().any(|action| message.contains(action)),
        "{message}"
    );
}

fn restart_without_cursors(code: &mut Code, picks: &Picks) -> Result<()> {
    restart_member(code, picks)?;
    code.session = Session::default();
    Ok(())
}

#[test]
fn a_restart_that_forgets_the_stored_cursors_fails_the_replay() {
    let actions = actions().map(|(name, action)| match name {
        "restartMember" => (name, restart_without_cursors as Action<Code>),
        _ => (name, action),
    });

    let message = disagreement(actions);

    assert!(message.contains("action `restartMember`"), "{message}");
}

/// Where the corpus first disagrees with `actions`.
fn disagreement<const N: usize>(actions: [(&'static str, Action<Code>); N]) -> String {
    let replay = Replay::new(Code::new, observe, actions);
    let error = replay.dir(&corpus("catch_up").unwrap()).unwrap_err();
    format!("{error:#}")
}

/// Replays the traces of random seeds that CI's fresh-trace job writes
/// into the directory `SHOAL_REPLAY_TRACES` names.
#[test]
#[ignore = "CI's fresh-trace job runs it on traces it writes"]
fn fresh_traces_replay() {
    let directory = std::env::var_os(REPLAY_TRACES).expect("SHOAL_REPLAY_TRACES names the traces");
    replay().dir(Path::new(&directory)).unwrap();
}
